//! Transfer the contained process identity only to the private outer QA
//! observer. Never send the Core socket, watchdog pipe or Tauri descriptors
//! to the sandbox. The outer observer sees a different numeric PID.
use super::ensure;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixDatagram;

pub fn bind(peer: &UnixDatagram, pid: u32) -> io::Result<()> {
    // SAFETY: pid belongs to the just-spawned, unreaped child. pidfd_open
    // creates a new CLOEXEC descriptor and takes no pointers.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::pid_t, 0) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let child = unsafe { OwnedFd::from_raw_fd(fd as RawFd) };
    let mut label = *b"contained";
    let mut iov = libc::iovec {
        iov_base: label.as_mut_ptr().cast(),
        iov_len: label.len(),
    };
    // CMSG macros require a cmsghdr-aligned buffer. Keep all buffers and
    // descriptors alive through the synchronous sendmsg call.
    let mut control = [0usize; 8];
    unsafe {
        let size = size_of::<RawFd>() as u32;
        let total = libc::CMSG_SPACE(size) as usize;
        ensure(total <= size_of_val(&control))?;
        let mut message: libc::msghdr = std::mem::zeroed();
        message.msg_iov = &mut iov;
        message.msg_iovlen = 1;
        message.msg_control = control.as_mut_ptr().cast();
        message.msg_controllen = total;
        let header = libc::CMSG_FIRSTHDR(&message);
        ensure(!header.is_null())?;
        (*header).cmsg_level = libc::SOL_SOCKET;
        (*header).cmsg_type = libc::SCM_RIGHTS;
        (*header).cmsg_len = libc::CMSG_LEN(size) as usize;
        libc::CMSG_DATA(header)
            .cast::<RawFd>()
            .write_unaligned(child.as_raw_fd());
        let n = libc::sendmsg(peer.as_raw_fd(), &message, libc::MSG_NOSIGNAL);
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        ensure(n == label.len() as isize)
    }
}
