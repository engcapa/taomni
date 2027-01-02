//! Termination proof for the stock Chromium syscall brokers only. On the
//! final F barrier send their verified kernel identities to PID 1. The CEF
//! process and all web children lack both ends of this one-shot channel.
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
        let mut owners = self
            .critical
            .iter()
            .filter(|key| self.observed.get(key) == Some(&Role::Broker(tag)));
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

#[cfg(test)]
mod tests {
    use super::*;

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
