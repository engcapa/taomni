//! QA-only desktop entry. This file is not a Cargo target or a product command.
//! Link the current application's release library and the unmodified Linux
//! plugin containment adapter. Only an inherited socket can start one probe.

#[cfg(sdk_compare)]
mod activation;
#[cfg(sdk_compare)]
use taomni_lib::plugin::host as containment;
#[cfg(not(sdk_compare))]
#[path = "../../../../src-tauri/src/plugin/host/containment.rs"]
mod containment;
#[cfg(not(sdk_compare))]
mod isolated;
mod kernel;
#[cfg(not(sdk_compare))]
mod launch;
#[cfg(sdk_compare)]
#[path = "sdk_launch.rs"]
mod launch;
mod pinned;
#[cfg(qa_sdk_switch)]
mod transition;

use std::fs::File;
use std::io::{self, Error};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixDatagram;
use std::path::Path;
use std::time::Duration;

fn ensure(value: bool) -> io::Result<()> {
    if !value {
        return Err(Error::other("invalid QA owner state"));
    }
    Ok(())
}

fn channel() -> io::Result<UnixDatagram> {
    let mut kind: libc::c_int = 0;
    let mut size = size_of_val(&kind) as libc::socklen_t;
    let null = File::open("/dev/null")?;
    // Keep the dedicated controller out of GTK, the WebView and subsequent
    // execs. No file descriptor or command is read from the environment.
    let private = unsafe {
        ensure(
            libc::getsockopt(
                0,
                libc::SOL_SOCKET,
                libc::SO_TYPE,
                (&mut kind as *mut libc::c_int).cast(),
                &mut size,
            ) == 0
                && kind == libc::SOCK_SEQPACKET,
        )?;
        let fd = libc::fcntl(0, libc::F_DUPFD_CLOEXEC, 3);
        ensure(fd >= 3)?;
        let result = OwnedFd::from_raw_fd(fd);
        ensure(libc::dup2(null.as_raw_fd(), 0) == 0)?;
        result
    };
    let peer = UnixDatagram::from(private);
    peer.set_read_timeout(Some(Duration::from_secs(65)))?;
    peer.set_write_timeout(Some(Duration::from_secs(2)))?;
    Ok(peer)
}

fn environment() -> io::Result<()> {
    ensure(unsafe { libc::getuid() != 0 && libc::getgid() != 0 })?;
    ensure(std::env::current_exe()? == Path::new("/opt/desktop/taomni"))?;
    ensure(std::fs::read_link("/proc/1/exe")?.ends_with("bwrap"))?;
    for (key, path) in [
        ("HOME", "/home/qa"),
        ("NEWMOB_DATA_DIR", "/home/qa/data"),
        ("NEWMOB_CACHE_DIR", "/home/qa/cache"),
        ("NEWMOB_CONFIG_DIR", "/home/qa/config"),
    ] {
        ensure(std::env::var(key).as_deref() == Ok(path))?;
    }
    ensure(!Path::new("/workspace").try_exists()?)?;
    let status = std::fs::read_to_string("/proc/self/status")?;
    for expected in [
        "NoNewPrivs:\t1",
        "CapEff:\t0000000000000000",
        "CapPrm:\t0000000000000000",
    ] {
        ensure(status.lines().any(|line| line == expected))?;
    }
    let network = std::fs::read_to_string("/proc/net/dev")?;
    let mut devices = network.lines().skip(2);
    ensure(
        devices
            .next()
            .is_some_and(|line| line.trim().starts_with("lo:"))
            && devices.next().is_none(),
    )
}

fn main() -> io::Result<()> {
    let mut args = std::env::args_os().skip(1);
    if let Some(first) = args.next() {
        ensure(first == containment::PLUGIN_WATCHDOG_ARG)?;
        std::process::exit(containment::run_plugin_watchdog(args));
    }
    environment()?;
    let peer = channel()?;
    // SAFETY: like src-tauri/src/main.rs this happens before any threads.
    unsafe { taomni_lib::linux_startup::prepare_desktop_environment() };
    taomni_lib::enable_plugin_watchdog_exec();
    #[cfg(not(sdk_compare))]
    containment::enable_plugin_watchdog_exec();
    // The thread that forks the host must remain alive while its child is
    // running. Linux ties PDEATHSIG to that thread, not the process group.
    std::thread::Builder::new()
        .name("offline-owner".into())
        .spawn(move || {
            if let Err(error) = launch::run(&peer) {
                eprintln!("offline desktop control stopped: {error}");
                let _ = peer.send(b"refused");
            }
        })?;
    taomni_lib::run();
    Ok(())
}
