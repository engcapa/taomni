//! A live SDK heartbeat alone cannot attest to the controlled CEF subtree.
//! Watch only the launcher we just spawned. No PID comes from the protocol.
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::process::Child;
use std::thread::{self, JoinHandle};

pub(super) struct Monitor {
    cancel: Option<UnixStream>,
    worker: Option<JoinHandle<()>>,
}

fn disarmed(child: RawFd, local: RawFd) -> bool {
    let watched = |fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    let mut fds = [watched(child), watched(local)];
    loop {
        // SAFETY: both descriptors are held by the worker until poll returns.
        let result = unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) };
        if result < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
            continue;
        }
        // An exit concurrent with disarm is still an unexpected exit.
        return result == 1
            && fds[0].revents == 0
            && fds[1].revents & libc::POLLHUP != 0
            && fds[1].revents & !(libc::POLLIN | libc::POLLHUP) == 0;
    }
}

impl Monitor {
    pub(super) fn arm(child: &Child) -> io::Result<Self> {
        // The sole Child owner cannot wait/reap while this call borrows it.
        // SAFETY: pidfd_open returns a fresh, close-on-exec descriptor.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, child.id(), 0u32) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: successful call above transferred ownership.
        let launcher = unsafe { OwnedFd::from_raw_fd(fd as RawFd) };
        let (cancel, wait) = UnixStream::pair()?;
        let worker = thread::Builder::new()
            .name("cef-qa-lifetime".into())
            .spawn(move || {
                if !disarmed(launcher.as_raw_fd(), wait.as_raw_fd()) {
                    // Only this disposable SDK executable. Close its heartbeat
                    // channel and release its lock even when no RPC is pending.
                    // SAFETY: _exit takes no pointers and returns to no caller.
                    unsafe { libc::_exit(123) };
                }
            })?;
        Ok(Self {
            cancel: Some(cancel),
            worker: Some(worker),
        })
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        drop(self.cancel.take());
        if let Some(worker) = self.worker.take() {
            if worker.join().is_err() {
                std::process::abort();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn only_local_hangup_disarms_the_monitor() {
        for (child_loss, local_close, expected) in [
            (false, true, true),
            (true, false, false),
            (true, true, false),
        ] {
            let (child, peer) = UnixStream::pair().unwrap();
            let (local, other) = UnixStream::pair().unwrap();
            if child_loss {
                drop(peer);
            }
            if local_close {
                drop(other);
            }
            assert_eq!(disarmed(child.as_raw_fd(), local.as_raw_fd()), expected);
        }
        let (child, _peer) = UnixStream::pair().unwrap();
        let (local, mut other) = UnixStream::pair().unwrap();
        other.write_all(b"x").unwrap();
        assert!(!disarmed(child.as_raw_fd(), local.as_raw_fd()));
    }
}
