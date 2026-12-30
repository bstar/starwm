// Keep discovery, DNS and control requests off the compositor thread.
use super::*;
use std::os::fd::OwnedFd;
use std::process::{Child, Command, Stdio};

pub(super) struct Worker {
    child: Child,
    socket: UnixStream,
    bytes: Vec<u8>,
    last: Instant,
}
impl Worker {
    pub fn start(compact: bool) -> std::io::Result<Self> {
        let (socket, peer) = UnixStream::pair()?;
        socket.set_nonblocking(true)?;
        let child = Command::new("python3")
            .args(["-I", "-c", include_str!("panel.py")])
            .stdin(Stdio::from(OwnedFd::from(peer.try_clone()?)))
            .stdout(Stdio::from(OwnedFd::from(peer)))
            .spawn()?;
        let mut worker = Self {
            child,
            socket,
            bytes: vec![],
            last: Instant::now(),
        };
        worker.send(json!({"compact":compact,"health":include_str!("health.py"),"devices":include_str!("devices.py"),"legacy_movie":include_str!("legacy_movie.py"),"bridge":include_str!("bridge.py")}))?;
        Ok(worker)
    }
    pub fn send(&mut self, msg: Value) -> std::io::Result<()> {
        let mut bytes = serde_json::to_vec(&msg)?;
        bytes.push(b'\n');
        self.socket.write_all(&bytes)
    }
    pub fn read(&mut self) -> std::io::Result<Option<Value>> {
        let mut buf = [0; 16384];
        for _ in 0..16 {
            if let Some(i) = self.bytes.iter().position(|&b| b == b'\n') {
                let line = self.bytes.drain(..=i).collect::<Vec<_>>();
                self.last = Instant::now();
                return Ok(Some(serde_json::from_slice(&line)?));
            }
            if self.bytes.len() > 1024 * 1024 || self.last.elapsed() > Duration::from_secs(12) {
                return Err(ErrorKind::TimedOut.into());
            }
            match self.socket.read(&mut buf) {
                Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                Ok(n) => self.bytes.extend_from_slice(&buf[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
