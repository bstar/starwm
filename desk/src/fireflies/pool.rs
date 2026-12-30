//! One sparse backing file for every wallpaper pulse on every monitor.
//! A layer owns two non-overlapping regions until the entire scene is dropped.
use super::*;

pub(super) const SLOTS: usize = 192;
const COPIES: usize = 2;
const REGION: usize = 256 * 1024;
const CAPACITY: usize = SLOTS * COPIES * REGION;

pub(super) struct Pool {
    file: std::fs::File,
    pool: wl_shm_pool::WlShmPool,
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.pool.destroy();
    }
}

fn region(slot: usize, copy: usize, width: i32, height: i32) -> Option<(usize, usize)> {
    if slot >= SLOTS || copy >= COPIES || width <= 0 || height <= 0 {
        return None;
    }
    let len = width.checked_mul(height)?.checked_mul(4)? as usize;
    (len <= REGION).then_some(((slot * COPIES + copy) * REGION, len))
}

impl Pool {
    pub(super) fn new(host: &Host) -> Option<Self> {
        let fd = unsafe { libc::memfd_create(c"starwm-pulses".as_ptr(), libc::MFD_CLOEXEC) };
        if fd < 0 {
            return None;
        }
        let file = unsafe { std::fs::File::from_raw_fd(fd) };
        file.set_len(CAPACITY as u64).ok()?;
        let pool = host.shm.create_pool(file.as_fd(), CAPACITY as i32, &host.qh, ());
        Some(Self { file, pool })
    }

    fn buffer(&self, host: &Host, slot: usize, copy: usize, w: i32, h: i32) -> Option<ShmBuf> {
        let (offset, len) = region(slot, copy, w, h)?;
        // ShmBuf unmaps this range on drop. Never remap a busy copy.
        let ptr = unsafe {
            libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE,
                       libc::MAP_SHARED, self.file.as_raw_fd(), offset as libc::off_t)
        };
        if ptr == libc::MAP_FAILED {
            return None;
        }
        let busy = Arc::new(AtomicBool::new(false));
        let fmt = wl_shm::Format::Argb8888;
        let buffer = self.pool.create_buffer(offset as i32, w, h, w * 4, fmt,
                                             &host.qh, HostBuf::Copy(busy.clone()));
        Some(ShmBuf { buffer, ptr: ptr.cast(), len, w, h, stride: w * 4, format: fmt as u32, busy })
    }

    pub(super) fn draw(&self, host: &Host, slot: usize, layer: &mut Layer,
                       cv: &Cv, rect: Rect) -> bool {
        let free = |b: &ShmBuf| !b.busy.load(Ordering::Acquire);
        let size = |b: &ShmBuf| (b.w, b.h) == (cv.w, cv.h);
        let i = if let Some(i) = layer.bufs.iter().position(|b| free(b) && size(b)) {
            i
        } else {
            let i = layer.bufs.iter().position(free).unwrap_or(layer.bufs.len());
            // Both copies may still be in flight. Retry on the next pulse.
            let Some(buf) = self.buffer(host, slot, i, cv.w, cv.h) else { return false };
            if i == layer.bufs.len() {
                layer.bufs.push(buf);
            } else {
                layer.bufs[i] = buf;
            }
            i
        };
        let b = &layer.bufs[i];
        assert_eq!(std::mem::size_of_val(cv.px.as_slice()), b.len);
        unsafe { std::ptr::copy_nonoverlapping(cv.px.as_ptr().cast::<u8>(), b.ptr, b.len) };
        let (x, y, w, h) = rect;
        layer.put(x, y);
        layer.present(i, w, h);
        true
    }
}

#[derive(Default)]
pub(super) struct Pressure {
    sampled: Option<Instant>,
    paused: bool,
}

fn pause(used: u64, limit: u64, paused: bool) -> bool {
    let reserve = if paused { 192 } else { 128 };
    limit.saturating_sub(used) < reserve.min(limit / 3)
        || used >= limit / 5 * if paused { 3 } else { 4 }
}

impl Pressure {
    pub(super) fn high(&mut self) -> bool {
        if self.sampled.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return self.paused;
        }
        self.sampled = Some(Instant::now());
        let mut r = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut r) } != 0 {
            return self.paused;
        }
        let count = std::fs::read_dir("/proc/self/fd").map(|fds| fds.count().saturating_sub(1) as u64);
        let high = match count {
            Ok(n) => pause(n, r.rlim_cur, self.paused),
            Err(_) => true,
        };
        if high != self.paused {
            eprintln!("starwm: wallpaper pulses {} (open descriptors {:?}, limit {})",
                      if high { "paused" } else { "resumed" }, count, r.rlim_cur);
        }
        self.paused = high;
        high
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_disjoint_ranges() {
        let mut end = 0;
        for slot in 0..SLOTS {
            for i in 0..COPIES {
                let (offset, len) = region(slot, i, 256, 256).unwrap();
                assert_eq!(offset, end);
                end += len;
            }
        }
        assert_eq!(end, CAPACITY);
        assert!(region(SLOTS, 0, 1, 1).is_none());
        assert!(region(0, COPIES, 1, 1).is_none());
        assert!(region(0, 0, 257, 256).is_none());
        assert!(region(0, 0, i32::MAX, 2).is_none());
        assert!(region(0, 0, 0, 1).is_none());
    }

    #[test]
    fn descriptor_pressure_has_hysteresis() {
        assert!(!pause(550, 1024, false));
        assert!(pause(850, 1024, false));
        assert!(pause(740, 1024, true));
        assert!(!pause(550, 1024, true));
        assert!(pause(170, 240, false));
        assert!(!pause(120, 240, true));
        assert!(pause(60000, 65536, false));
    }
}
