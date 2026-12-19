//! Bridge client timeline points to hosts with implicit DMA-BUF fences.
//! A buffer can be submitted again with a different pair of points. Give
//! each explicit use a distinct host object and retire it on release.
use super::*;
use smithay::backend::{allocator::dmabuf::Dmabuf, drm::DrmDeviceFd};
use smithay::utils::DeviceFd;
use smithay::wayland::drm_syncobj::{
    supports_syncobj_eventfd, DrmSyncPoint, DrmSyncobjCachedState, DrmSyncobjHandler, DrmSyncobjState,
};

smithay::delegate_drm_syncobj!(State);

impl DrmSyncobjHandler for State {
    fn drm_syncobj_state(&mut self) -> Option<&mut DrmSyncobjState> {
        self.syncobj.as_mut()
    }
}

pub(super) fn enable(dh: &DisplayHandle) -> Option<DrmSyncobjState> {
    use std::os::unix::fs::MetadataExt;
    let dev = render_node()?;
    let path = std::fs::read_dir("/dev/dri").ok()?.flatten().find(|e| e.metadata().is_ok_and(|m| m.rdev() == dev))?.path();
    let fd: OwnedFd = std::fs::OpenOptions::new().read(true).write(true).open(path).ok()?.into();
    let device = DrmDeviceFd::new(DeviceFd::from(fd));
    supports_syncobj_eventfd(&device).then(|| DrmSyncobjState::new::<State>(dh, device))
}

pub(super) fn acquire(state: &mut State, _: &DisplayHandle, surface: &WlSurface) {
    let point = compositor::with_states(surface, |s| {
        s.cached_state.get::<DrmSyncobjCachedState>().pending().acquire_point.clone()
    });
    let Some(point) = point else { return };
    let Some(client) = surface.client() else { return };
    let Some(handle) = &state.loop_handle else { return };
    let Ok((blocker, source)) = point.generate_blocker() else {
        surface.post_error(0u32, "cannot watch acquire fence".to_owned());
        return;
    };
    let dh = state.dh.clone();
    if handle.insert_source(source, move |_, _, state| {
        if let Some(data) = client.get_data::<ClientState>() {
            data.compositor.blocker_cleared(state, &dh);
        }
        Ok(())
    }).is_ok() {
        compositor::add_blocker(surface, blocker);
    } else {
        surface.post_error(0u32, "cannot register acquire fence".to_owned());
    }
}

pub(super) fn take_release(surface: &WlSurface) -> Option<DrmSyncPoint> {
    compositor::with_states(surface, |s| {
        let mut cache = s.cached_state.get::<DrmSyncobjCachedState>();
        let current = cache.current();
        current.acquire_point.take();
        current.release_point.take()
    })
}

pub struct Release {
    pub buffer: Dmabuf,
    pub point: DrmSyncPoint,
}

impl Release {
    pub(super) fn retire(&self, state: &State) {
        // wl_buffer.release can precede completion of the host GPU's reads.
        // POLLOUT on every plane waits for both read and write fences.
        if let Ok((_, source)) = self.buffer.generate_blocker(Interest::WRITE) {
            let point = self.point.clone();
            if let Some(handle) = &state.loop_handle {
                if let Err(err) = handle.insert_source(source, move |_, _, _| {
                    if let Err(err) = point.signal() {
                        eprintln!("starwm: release fence: {err}");
                    }
                    Ok(())
                }) {
                    eprintln!("starwm: cannot watch release fence: {err}");
                }
            }
        } else if let Err(err) = self.point.signal() {
            eprintln!("starwm: release fence: {err}");
        }
    }
}
