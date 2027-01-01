//! Kernel credentials for the two fixed bootstrap protocols in the
//! isolated SDK. No JS, page, local file, or process title can answer
//! these checks. The only seccomp response is an unconditional denial.
use super::{gap, start};
use std::{
    collections::BTreeSet,
    fs::File,
    io, mem,
    os::fd::{AsRawFd, FromRawFd},
    path::PathBuf,
};

const SETUP_FD: i32 = 195;
const PROBE_FD: i32 = 199;
const PROBE_NR: i32 = 0x3fff0158;
const PROBE_SIGNAL: i32 = 60;
const X86_64: u32 = 0xc000003e;

fn failed() -> io::Error {
    gap("browser-linux-sandbox-proof")
}

struct Owner {
    id: u32,
    file: File,
}
impl Owner {
    fn open(id: u32) -> io::Result<Self> {
        // SAFETY: pidfd_open returns one new owned fd on success.
        unsafe {
            let fd = libc::syscall(libc::SYS_pidfd_open, id, 0);
            if fd < 0 {
                return Err(gap("browser-linux-pidfd"));
            }
            Ok(Self {
                id,
                file: File::from_raw_fd(fd as i32),
            })
        }
    }

    fn borrow(&self, fd: i32) -> io::Result<File> {
        // SAFETY: only the two fixed, read-only protocol endpoints of the
        // already attributed signed child are ever requested.
        unsafe {
            let copy = libc::syscall(libc::SYS_pidfd_getfd, self.file.as_raw_fd(), fd, 0);
            if copy < 0 {
                return Err(gap("browser-linux-proof-fd"));
            }
            Ok(File::from_raw_fd(copy as i32))
        }
    }

    fn challenge(&self, worker: bool) -> io::Result<u64> {
        let listener = self.borrow(PROBE_FD)?;
        let fd = listener.as_raw_fd();
        let mut poll = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: kernel structures have the native x86-64 UAPI layout.
        // The signal goes exclusively to the pinned zygote, after verifying
        // its birth time, executable, filters, confinement and ancestry.
        unsafe {
            let mut event: libc::seccomp_notif = mem::zeroed();
            if libc::poll(&mut poll, 1, 0) != 0
                || libc::syscall(
                    libc::SYS_pidfd_send_signal,
                    self.file.as_raw_fd(),
                    PROBE_SIGNAL,
                    std::ptr::null::<libc::siginfo_t>(),
                    0,
                ) != 0
                || libc::poll(&mut poll, 1, 1000) != 1
                || poll.revents != libc::POLLIN
                || libc::ioctl(fd, libc::SECCOMP_IOCTL_NOTIF_RECV, &mut event) != 0
            {
                return Err(gap("browser-zygote-challenge"));
            }
            let response = libc::seccomp_notif_resp {
                id: event.id,
                val: 0,
                error: -libc::EACCES,
                flags: 0,
            };
            if libc::ioctl(fd, libc::SECCOMP_IOCTL_NOTIF_SEND, &response) != 0 {
                return Err(failed());
            }
            validate(&event, self.id, worker)
        }
    }

    fn bootstrap(&self, kind: u8) -> io::Result<()> {
        let reader = self.borrow(SETUP_FD)?;
        let mut helper = 0;
        for step in [b'P', b'E', kind, 0] {
            let (pid, data, len) = packet(&reader)?;
            if step == kind {
                if pid <= 1 || pid == self.id {
                    return Err(failed());
                }
                helper = pid;
            } else if pid != self.id {
                return Err(failed());
            }
            if step == 0 {
                if len != mem::size_of_val(&data) || data[0] == 0 {
                    return Err(failed());
                }
            } else if len != 1 || data[0] != u64::from(step) {
                return Err(failed());
            }
        }
        // An unreaped mapper or root helper is a live, unclassified process.
        if helper == 0 || PathBuf::from(format!("/proc/{helper}")).try_exists()? {
            return Err(gap("browser-setup-not-reaped"));
        }
        let mut poll = libc::pollfd {
            fd: reader.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: a single valid descriptor remains owned for this poll.
        if unsafe { libc::poll(&mut poll, 1, 0) } != 0 {
            return Err(gap("browser-setup-extra-record"));
        }
        Ok(())
    }
}

fn validate(event: &libc::seccomp_notif, pid: u32, worker: bool) -> io::Result<u64> {
    let token = event.data.args[0];
    if event.pid != pid
        || event.flags != 0
        || event.data.arch != X86_64
        || event.data.nr != PROBE_NR
        || token == 0
        || event.data.args != [token, u64::from(worker), 0, 0, 0, 0]
    {
        return Err(gap("browser-zygote-proof-mismatch"));
    }
    Ok(token)
}

fn packet(socket: &File) -> io::Result<(u32, [u64; 4], usize)> {
    let mut data = [0u64; 4];
    let mut storage = [0usize; 8];
    let mut iov = libc::iovec {
        iov_base: data.as_mut_ptr().cast(),
        iov_len: mem::size_of_val(&data),
    };
    // SAFETY: buffers for payload and credentials are owned, aligned and
    // live through recvmsg. Every unwanted SCM_RIGHTS fd is closed.
    unsafe {
        let mut msg: libc::msghdr = mem::zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = storage.as_mut_ptr().cast();
        msg.msg_controllen = mem::size_of_val(&storage);
        let len = libc::recvmsg(
            socket.as_raw_fd(),
            &mut msg,
            libc::MSG_DONTWAIT | libc::MSG_CMSG_CLOEXEC,
        );
        if len <= 0 {
            return Err(gap("browser-setup-record-missing"));
        }
        let mut head = libc::CMSG_FIRSTHDR(&msg);
        let mut valid = msg.msg_flags & (libc::MSG_TRUNC | libc::MSG_CTRUNC) == 0;
        let mut pid = 0;
        while !head.is_null() {
            let bytes = (*head).cmsg_len - libc::CMSG_LEN(0) as usize;
            let value = libc::CMSG_DATA(head);
            match ((*head).cmsg_level, (*head).cmsg_type) {
                (libc::SOL_SOCKET, libc::SCM_CREDENTIALS)
                    if pid == 0 && bytes == mem::size_of::<libc::ucred>() =>
                {
                    let peer = value.cast::<libc::ucred>().read_unaligned();
                    if peer.uid != libc::getuid() || peer.gid != libc::getgid() || peer.pid <= 1 {
                        valid = false;
                    }
                    pid = peer.pid as u32;
                }
                (libc::SOL_SOCKET, libc::SCM_RIGHTS) => {
                    for i in 0..bytes / mem::size_of::<i32>() {
                        drop(File::from_raw_fd(
                            value.cast::<i32>().add(i).read_unaligned(),
                        ));
                    }
                    valid = false;
                }
                _ => valid = false,
            }
            head = libc::CMSG_NXTHDR(&msg, head);
        }
        if !valid || pid <= 1 {
            return Err(failed());
        }
        Ok((pid, data, len as usize))
    }
}

#[derive(Default)]
pub(super) struct Evidence {
    verified: BTreeSet<(u32, u64)>,
    nonces: BTreeSet<u64>,
}
impl Evidence {
    pub fn check(&mut self, pid: u32, role: u8, worker: bool) -> io::Result<()> {
        let entry = PathBuf::from(format!("/proc/{pid}"));
        let stamp = start(&entry)?;
        if self.verified.contains(&(pid, stamp)) {
            return Ok(());
        }
        let task = Owner::open(pid)?;
        if start(&entry)? != stamp {
            return Err(failed());
        }
        match role {
            b'z' => {
                if !worker {
                    task.bootstrap(b'S')?;
                }
                if !self.nonces.insert(task.challenge(worker)?) {
                    return Err(gap("browser-duplicate-zygote-receipt"));
                }
            }
            b'n' | b'g' if !worker => task.bootstrap(b'M')?,
            _ => return Err(failed()),
        }
        if start(&entry)? != stamp {
            return Err(failed());
        }
        self.verified.insert((pid, stamp));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neither_filter_counts_nor_a_different_role_can_answer_a_challenge() {
        // SAFETY: the entire zero-initialized UAPI struct contains integer fields.
        let mut notice: libc::seccomp_notif = unsafe { mem::zeroed() };
        notice.pid = 921;
        notice.data.arch = X86_64;
        notice.data.nr = PROBE_NR;
        notice.data.args = [48, 1, 0, 0, 0, 0];
        assert_eq!(validate(&notice, 921, true).unwrap(), 48);
        assert!(validate(&notice, 921, false).is_err());
        assert!(validate(&notice, 920, true).is_err());
        notice.data.args[0] = 0;
        assert!(validate(&notice, 921, true).is_err());
        notice.data.args[0] = 1;
        notice.data.nr = libc::SYS_openat as i32;
        assert!(validate(&notice, 921, true).is_err());
    }
}
