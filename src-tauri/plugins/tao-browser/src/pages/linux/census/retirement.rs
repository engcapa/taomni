//! Termination proof for the stock Chromium syscall brokers and the
//! independent namespace SDK's GPU guardian. Only stock brokers use the
//! one-shot PID 1 channel. The CEF process and web children lack both ends.
use super::{Census, Role, gap, start};
use std::{
    fs::File,
    io, mem,
    os::fd::{AsRawFd, FromRawFd},
    path::PathBuf,
};

fn denied() -> io::Error {
    gap("browser-retirement-owner")
}

impl Census {
    fn broker(&self, tag: u8) -> io::Result<File> {
        self.pin_owner(Role::Broker(tag))
    }

    fn pin_owner(&self, role: Role) -> io::Result<File> {
        let mut owners = self
            .critical
            .iter()
            .filter(|key| self.observed.get(key) == Some(&role));
        let &(pid, created) = owners.next().ok_or_else(denied)?;
        if owners.next().is_some() {
            return Err(denied());
        }
        // SAFETY: a successful pidfd_open returns a fresh descriptor.
        let file = unsafe {
            let fd = libc::syscall(libc::SYS_pidfd_open, pid, 0);
            if fd < 0 {
                return Err(denied());
            }
            File::from_raw_fd(fd as i32)
        };
        let path = PathBuf::from(format!("/proc/{pid}"));
        if start(&path)? != created {
            return Err(denied());
        }
        Ok(file)
    }

    pub(in crate::pages::linux) fn authorize_brokers(&self, endpoint: &File) -> io::Result<()> {
        if !self.vendor || !self.ready || self.diagnostic {
            return Err(denied());
        }
        let gpu = self.broker(b'g')?;
        let network = self.broker(b'n')?;
        let fds = [gpu.as_raw_fd(), network.as_raw_fd()];
        let mut tag = b'F';
        let mut io = libc::iovec {
            iov_base: (&raw mut tag).cast(),
            iov_len: 1,
        };
        let mut buffer = [0usize; 8];
        let size = mem::size_of_val(&fds);
        // SAFETY: sendmsg borrows both pidfds and a stack-aligned buffer
        // synchronously. No accepted process receives the listener itself.
        unsafe {
            let mut message: libc::msghdr = mem::zeroed();
            message.msg_iov = &mut io;
            message.msg_iovlen = 1;
            message.msg_control = buffer.as_mut_ptr().cast();
            message.msg_controllen = libc::CMSG_SPACE(size as u32) as usize;
            if message.msg_controllen > mem::size_of_val(&buffer) {
                return Err(denied());
            }
            let header = libc::CMSG_FIRSTHDR(&message);
            if header.is_null() {
                return Err(denied());
            }
            (*header).cmsg_len = libc::CMSG_LEN(size as u32) as usize;
            (*header).cmsg_level = libc::SOL_SOCKET;
            (*header).cmsg_type = libc::SCM_RIGHTS;
            std::ptr::copy_nonoverlapping(fds.as_ptr().cast(), libc::CMSG_DATA(header), size);
            if libc::sendmsg(
                endpoint.as_raw_fd(),
                &message,
                libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL,
            ) != 1
            {
                return Err(denied());
            }
        }
        Ok(())
    }
}

#[cfg(feature = "linux-namespace-comparison")]
impl super::super::Guard {
    // Pin the single authenticated GPU guardian before F. Chromium may
    // finish its own shutdown while the worker is still draining Mojo.
    pub fn pin_gpu_keeper(&self) -> io::Result<File> {
        if !self.census.ready || self.census.vendor || self.census.diagnostic {
            return Err(denied());
        }
        self.census.pin_owner(Role::Keeper(b'g'))
    }

    pub fn await_gpu_keeper(&self, handle: &File, until: std::time::Instant) -> io::Result<()> {
        let mut item = libc::pollfd {
            fd: handle.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        while self.current() && std::time::Instant::now() < until {
            // SAFETY: poll borrows one live pidfd and one stack entry.
            let ready = unsafe { libc::poll(&mut item, 1, 15) };
            if ready < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
                return Err(denied());
            }
            if ready == 1 {
                if item.revents & !libc::POLLHUP == libc::POLLIN
                    && self.current()
                    && std::time::Instant::now() < until
                {
                    return Ok(());
                }
                return Err(denied());
            }
        }
        Err(denied())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "linux-namespace-comparison")]
    #[test]
    fn gpu_shutdown_requires_exactly_one_verified_live_keeper() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join(super::super::IMAGE), b"test").unwrap();
        let me = std::process::id();
        let mut census = Census::new(me, root.path(), false, false, false, false).unwrap();
        let live = (me, census.created);
        let stale = (me, census.created + 1);
        let keeper = Role::Keeper(b'g');
        census.observed.insert(live, keeper);
        assert!(census.pin_owner(keeper).is_err());
        census.critical.insert(live);
        for role in [Role::Broker(b'g'), Role::Keeper(b'n'), Role::Child(b'g')] {
            census.observed.insert(live, role);
            assert!(census.pin_owner(keeper).is_err());
        }
        census.observed.insert(live, keeper);
        assert!(census.pin_owner(keeper).is_ok());
        census.observed.insert(stale, keeper);
        census.critical.insert(stale);
        assert!(census.pin_owner(keeper).is_err());
        census.critical.remove(&live);
        assert!(census.pin_owner(keeper).is_err());
    }

    #[test]
    fn an_unverified_disappeared_or_reused_pid_never_authorizes_a_broker_exit() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join(super::super::IMAGE), b"test").unwrap();
        let me = std::process::id();
        let mut census = Census::new(me, root.path(), false, false, false, false).unwrap();
        let live = (me, census.created);
        let stale = (me, census.created + 1);
        census.critical.insert(live);
        census.observed.insert(live, Role::Child(b'n'));
        assert!(census.broker(b'n').is_err());
        census.observed.insert(live, Role::Broker(b'n'));
        assert!(census.broker(b'g').is_err());
        census.critical.insert(stale);
        census.observed.insert(stale, Role::Broker(b'n'));
        assert!(census.broker(b'n').is_err());
        census.critical.remove(&live);
        assert!(census.broker(b'n').is_err());
        census.critical.clear();
        assert!(census.broker(b'n').is_err());
    }
}
