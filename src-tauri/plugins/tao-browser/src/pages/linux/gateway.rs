//! One network namespace, packet gate, userspace network stack and lifetime
//! per launch. The CEF process cannot retain the TAP or enter the host stack.
use crate::pages::bootstrap::Route;
use std::{
    ffi::c_void,
    fs::File,
    io, mem,
    net::Ipv4Addr,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::net::UnixStream,
    },
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
    thread::{self, JoinHandle},
    time::Instant,
};
use taomni_browser_routing::flow::{Direction, Gate, Path, Traffic};

const SEALED: u8 = 0;
const LIVE: u8 = 1;
const PAUSED: u8 = 2;
const ENDING: u8 = 3;
const LOST: u8 = 4;

fn denied() -> io::Error {
    io::Error::other("browser-egress-gate")
}

unsafe extern "C" {
    fn tao_run_gateway(
        tap: libc::c_int,
        loopback: libc::c_int,
        owner: *mut c_void,
        inspect: unsafe extern "C" fn(*mut c_void, *const u8, usize, libc::c_int) -> libc::c_int,
    ) -> libc::c_int;
}

#[derive(Default)]
pub(crate) struct Counts {
    // Inbound and outbound counters never include payloads, names or tokens.
    pub frames: [[u64; 9]; 2],
}

struct Observer {
    state: Arc<AtomicU8>,
    active: bool,
    gate: Gate,
    counts: Counts,
}

unsafe extern "C" fn inspect(
    owner: *mut c_void,
    data: *const u8,
    len: usize,
    dir: libc::c_int,
) -> libc::c_int {
    // SAFETY: tao_run_gateway invokes this synchronously on its calling
    // thread only. The observer outlives that call, including slirp_cleanup.
    let observer = unsafe { &mut *owner.cast::<Observer>() };
    match observer.state.load(Ordering::Acquire) {
        LIVE if !observer.active => {
            observer.gate.activate();
            observer.active = true;
        }
        LIVE | SEALED => (),
        // Keep the worker and connection tracking alive during admission of
        // another renderer. No packet in either direction reaches libslirp.
        PAUSED => return i32::from(dir == 2),
        _ => return 0,
    }
    if dir == 2 {
        return 1;
    }
    if data.is_null() || len > 65536 || !(0..=1).contains(&dir) {
        observer.state.store(LOST, Ordering::Release);
        return 0;
    }
    // SAFETY: this is a bounded libslirp frame or the stack buffer just
    // filled from TAP. No borrowed memory is retained by Gate.
    let bytes = unsafe { std::slice::from_raw_parts(data, len) };
    let direction = if dir == 0 {
        Direction::Out
    } else {
        Direction::In
    };
    let result = observer.gate.ethernet(bytes, direction, Instant::now());
    let count = &mut observer.counts.frames[dir as usize][result as usize];
    *count = count.saturating_add(1);
    i32::from(result != Traffic::Denied && observer.state.load(Ordering::Acquire) == LIVE)
}

pub(super) struct Gateway {
    state: Arc<AtomicU8>,
    worker: Option<JoinHandle<io::Result<Counts>>>,
}

impl Gateway {
    pub fn receive(
        socket: &UnixStream,
        route: Route,
        restricted: bool,
        diagnostic: bool,
    ) -> io::Result<Self> {
        let tap = receive(socket, b'T')?;
        certify(&tap)?;
        let guest = route.guest()?;
        let path = if restricted {
            if !matches!(route, Route::AuthenticatedRelay(_)) {
                return Err(denied());
            }
            Path::Restricted(guest.ok_or_else(denied)?)
        } else {
            guest.map_or(Path::Direct, Path::Fixed)
        };
        let ordinary = !diagnostic && !restricted;
        let loopback = ordinary && path == Path::Direct
            || guest.is_some_and(|p| p.ip() == Ipv4Addr::new(10, 0, 2, 2));
        let state = Arc::new(AtomicU8::new(SEALED));
        let watch = state.clone();
        let worker = thread::Builder::new()
            .name("browser-egress".into())
            .spawn(move || {
                let mut observer = Observer {
                    state: watch.clone(),
                    active: false,
                    counts: Counts::default(),
                    gate: if ordinary {
                        Gate::browser(path)
                    } else {
                        Gate::new(path)
                    },
                };
                // SAFETY: the owner and TAP are exclusively owned here. All
                // callbacks complete and libslirp is destroyed before return.
                let result = unsafe {
                    tao_run_gateway(
                        tap.as_raw_fd(),
                        i32::from(loopback),
                        (&raw mut observer).cast(),
                        inspect,
                    )
                };
                observer.gate.revoke();
                if result != 0 || watch.load(Ordering::Acquire) != ENDING {
                    watch.store(LOST, Ordering::Release);
                    return Err(denied());
                }
                Ok(observer.counts)
            })?;
        Ok(Self {
            state,
            worker: Some(worker),
        })
    }

    pub fn activate(&self) -> io::Result<()> {
        self.state
            .compare_exchange(SEALED, LIVE, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| ())
            .map_err(|_| denied())
    }

    pub fn current(&self) -> bool {
        self.state.load(Ordering::Acquire) < ENDING
            && self.worker.as_ref().is_some_and(|w| !w.is_finished())
    }

    pub fn finish(&mut self) -> io::Result<Counts> {
        self.state.fetch_max(ENDING, Ordering::AcqRel);
        self.worker
            .take()
            .ok_or_else(denied)?
            .join()
            .map_err(|_| denied())?
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
        if self.worker.is_some() {
            let _ = self.finish();
        }
    }
}

pub(super) fn receive(socket: &UnixStream, expected: u8) -> io::Result<File> {
    let mut storage = [0usize; 8];
    let mut tag = [0u8; 1];
    let mut iov = libc::iovec {
        iov_base: tag.as_mut_ptr().cast(),
        iov_len: 1,
    };
    // SAFETY: zeroed msghdr has no borrowed fields. The aligned ancillary
    // buffer outlives recvmsg and CMSG access. Adopt each received fd once
    // before evaluating the envelope so malformed messages cannot leak fds.
    unsafe {
        let mut message: libc::msghdr = mem::zeroed();
        message.msg_iov = &mut iov;
        message.msg_iovlen = 1;
        message.msg_control = storage.as_mut_ptr().cast();
        message.msg_controllen = mem::size_of_val(&storage);
        match libc::recvmsg(socket.as_raw_fd(), &mut message, libc::MSG_CMSG_CLOEXEC) {
            -1 => return Err(io::Error::last_os_error()),
            0 => return Err(io::ErrorKind::UnexpectedEof.into()),
            1 => (),
            _ => return Err(denied()),
        }
        let mut received = Vec::new();
        let mut header = libc::CMSG_FIRSTHDR(&message);
        let mut valid = true;
        while !header.is_null() {
            if (*header).cmsg_level == libc::SOL_SOCKET && (*header).cmsg_type == libc::SCM_RIGHTS {
                let bytes = (*header).cmsg_len - libc::CMSG_LEN(0) as usize;
                let ptr = libc::CMSG_DATA(header).cast::<libc::c_int>();
                for i in 0..bytes / mem::size_of::<libc::c_int>() {
                    received.push(File::from_raw_fd(ptr.add(i).read_unaligned()));
                }
            } else {
                valid = false;
            }
            header = libc::CMSG_NXTHDR(&message, header);
        }
        if !valid
            || tag[0] != expected
            || received.len() != 1
            || message.msg_flags & (libc::MSG_CTRUNC | libc::MSG_TRUNC) != 0
        {
            return Err(denied());
        }
        received.pop().ok_or_else(denied)
    }
}

fn certify(tap: &File) -> io::Result<()> {
    // SAFETY: the received file is owned and both kernel output buffers
    // are valid and correctly aligned for this fd inspection.
    unsafe {
        let fd = tap.as_raw_fd();
        let mut interface: libc::ifreq = mem::zeroed();
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags < 0
            || flags & libc::O_NONBLOCK == 0
            || libc::ioctl(fd, libc::TUNGETIFF, &mut interface) != 0
            || interface.ifr_name[..5] != [116, 97, 111, 48, 0]
            || i32::from(interface.ifr_ifru.ifru_flags)
                & (libc::IFF_TAP | libc::IFF_NO_PI | libc::IFF_VNET_HDR)
                != libc::IFF_TAP | libc::IFF_NO_PI
        {
            return Err(denied());
        }
        Ok(())
    }
}
/// A namespace SDK has a second, service-local network namespace. Before
/// the first renderer receipt its only socket is a one-shot listener
/// created in the browser namespace and transferred to the supervisor.
pub(super) enum Boundary {
    Pending(std::os::unix::net::UnixListener, Route, bool),
    Attached(Gateway),
}

impl Boundary {
    pub fn receive(
        socket: &UnixStream,
        route: Route,
        diagnostic: bool,
        restricted: bool,
    ) -> io::Result<Self> {
        use std::os::{fd::OwnedFd, linux::net::SocketAddrExt, unix::net::UnixListener};
        if diagnostic || !super::NAMESPACE_SDK {
            return Ok(Self::Attached(Gateway::receive(
                socket, route, restricted, diagnostic,
            )?));
        }
        let fd = OwnedFd::from(receive(socket, b'L')?);
        let listener = UnixListener::from(fd);
        if listener.local_addr()?.as_abstract_name() != Some(b"tao-browser-network-v3") {
            return Err(denied());
        }
        listener.set_nonblocking(true)?;
        Ok(Self::Pending(listener, route, restricted))
    }

    pub fn connect(&mut self) -> io::Result<Option<u32>> {
        let Self::Pending(listener, route, restricted) = self else {
            // The census independently requires a service PID for a
            // normal namespace launch and forbids one in diagnostics.
            return Ok(None);
        };
        let mut request = libc::pollfd {
            fd: listener.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: exactly one owned descriptor, one bounded timeout and no
        // other thread reads from or closes this listener.
        if unsafe { libc::poll(&mut request, 1, 2000) } != 1 || request.revents != libc::POLLIN {
            return Err(denied());
        }
        let (stream, _) = listener.accept()?;
        stream.set_read_timeout(Some(std::time::Duration::from_secs(2)))?;
        let pid = peer(&stream)?;
        let gate = Gateway::receive(&stream, *route, *restricted, false)?;
        if !matches!(listener.accept(), Err(e) if e.kind() == io::ErrorKind::WouldBlock) {
            return Err(denied());
        }
        *self = Self::Attached(gate);
        Ok(Some(pid))
    }

    pub fn activate(&self) -> io::Result<()> {
        match self {
            Self::Attached(gateway) => gateway.activate(),
            Self::Pending(..) => Err(denied()),
        }
    }

    pub fn pause(&self, paused: bool) -> io::Result<()> {
        let Self::Attached(gateway) = self else {
            return Err(denied());
        };
        let (from, to) = if paused {
            (LIVE, PAUSED)
        } else {
            (PAUSED, LIVE)
        };
        gateway
            .state
            .compare_exchange(from, to, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| ())
            .map_err(|_| denied())
    }

    pub fn current(&self) -> bool {
        match self {
            Self::Attached(gateway) => gateway.current(),
            Self::Pending(..) => true,
        }
    }

    pub fn finish(&mut self) -> io::Result<Counts> {
        match self {
            Self::Attached(gateway) => gateway.finish(),
            Self::Pending(..) => Err(denied()),
        }
    }
}

fn peer(stream: &UnixStream) -> io::Result<u32> {
    // SAFETY: SO_PEERCRED reports the peer in the receiving process's PID
    // namespace. Check its signed image, guard and start time in Census.
    unsafe {
        let mut credentials: libc::ucred = mem::zeroed();
        let expected = mem::size_of_val(&credentials) as libc::socklen_t;
        let mut length = expected;
        if libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut credentials).cast(),
            &mut length,
        ) != 0
            || length != expected
            || credentials.uid != libc::getuid()
            || credentials.gid != libc::getgid()
            || credentials.pid <= 1
        {
            return Err(denied());
        }
        Ok(credentials.pid as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paused_inspection_denies_both_directions_and_cannot_revive_a_lost_boundary() {
        let state = Arc::new(AtomicU8::new(SEALED));
        let boundary = Boundary::Attached(Gateway {
            state: state.clone(),
            worker: None,
        });
        let mut observer = Observer {
            state: state.clone(),
            active: false,
            counts: Counts::default(),
            gate: Gate::new(Path::Direct),
        };
        let mut check = |dir| {
            // SAFETY: the pointer belongs to this call and no frame is supplied.
            unsafe {
                inspect(
                    (&mut observer as *mut Observer).cast(),
                    std::ptr::null(),
                    0,
                    dir,
                )
            }
        };
        assert!(boundary.pause(false).is_err());
        boundary.activate().unwrap();
        assert_eq!(check(2), 1);
        boundary.pause(true).unwrap();
        assert_eq!(check(0), 0);
        assert_eq!(check(1), 0);
        assert_eq!(check(2), 1);
        assert!(boundary.activate().is_err());
        boundary.pause(false).unwrap();
        assert_eq!(state.load(Ordering::Acquire), LIVE);
        boundary.pause(true).unwrap();
        state.store(LOST, Ordering::Release);
        assert!(boundary.pause(false).is_err());
        assert_eq!(check(2), 0);
    }

    #[test]
    fn a_peer_that_exits_before_sending_the_service_listener_is_not_a_timeout() {
        let (control, child) = UnixStream::pair().unwrap();
        drop(child);
        let failure = receive(&control, b'L').unwrap_err();
        assert_eq!(failure.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn a_service_tag_without_its_kernel_descriptor_never_opens_the_gate() {
        use std::io::Write;

        let (control, mut child) = UnixStream::pair().unwrap();
        child.write_all(b"L").unwrap();
        let failure = receive(&control, b'L').unwrap_err();
        assert_eq!(failure.to_string(), "browser-egress-gate");
    }
}
