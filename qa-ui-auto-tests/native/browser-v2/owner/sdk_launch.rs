//! Exercise the shipping RPC supervisor in the isolated desktop only.
//! The test build has no path from the renderer to this module.
use super::{ensure, kernel, pinned};
use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::os::unix::net::UnixDatagram;
use std::path::Path;
use std::time::{Duration, Instant};
use taomni_lib::plugin::host::{
    HostProcess, HostProfileConfig, HostState, HostSupervisorConfig, HostTick,
};
use taomni_plugin_api::services::ProfileGeneration;
use taomni_profile_locks::{
    LeaseError, LeaseKind, PluginDataLease, PluginSlug, ProfileRoot, ProfileStateLease,
};

const MODULE: &str = "taomni-plugin-tao-browser";
const VERSION: &str = "0.0.3-qa.1";
const OPEN: &str = "cefqa/open";
const CLOSE: &str = "cefqa/close";
const ROOT: &str = "/home/qa/data/com.taomni.app.qa";
const IMAGES: &str = "/opt/input/images";
const HOST: &str = "/opt/input/images/taomni_cef_host_qa";

fn send(peer: &UnixDatagram, frame: &[u8]) -> io::Result<()> {
    ensure(peer.send(frame)? == frame.len())
}

fn expect(peer: &UnixDatagram, expected: &[u8]) -> io::Result<()> {
    let mut frame = [0; 64];
    let size = peer.recv(&mut frame)?;
    ensure(&frame[..size] == expected)
}

fn generation(root: &ProfileRoot) -> io::Result<ProfileGeneration> {
    // Look up only the current desktop's existing state. This observer
    // cannot create a missing generation or repair the profile.
    let _lease = ProfileStateLease::try_acquire(root).map_err(io::Error::other)?;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(root.path().join(".profile-state.json"))?;
    let meta = file.metadata()?;
    ensure(
        meta.is_file()
            && meta.nlink() == 1
            && meta.uid() == unsafe { libc::getuid() }
            && meta.len() <= 512,
    )?;
    let mut bytes = Vec::new();
    file.take(513).read_to_end(&mut bytes)?;
    ensure(bytes.len() as u64 == meta.len())?;
    let state: serde_json::Value = serde_json::from_slice(&bytes)?;
    ensure(state.as_object().is_some_and(|o| o.len() == 2) && state["formatVersion"] == 1)?;
    ProfileGeneration::parse(state["generation"].as_str().unwrap_or("")).map_err(io::Error::other)
}

fn host_pid(pid: u32) -> io::Result<()> {
    ensure(pid > 1 && pid < i32::MAX as u32)?;
    let entry = format!("/proc/{pid}");
    let status = fs::read_to_string(format!("{entry}/status"))?;
    let parent = format!("PPid:\t{}", std::process::id());
    ensure(
        status.lines().any(|line| line == parent)
            && fs::read_link(format!("{entry}/exe"))? == Path::new(HOST)
            && !fs::read_to_string(format!("{entry}/maps"))?.contains("libcef.so")
            && unsafe { libc::getpgid(pid as i32) } == pid as i32,
    )
}

fn healthy(host: &mut HostProcess) -> io::Result<()> {
    ensure(matches!(host.tick(), HostTick::Healthy) && host.state() == HostState::Running)
}

enum Stop {
    Closed,
    Lost,
}

fn session(peer: &UnixDatagram, host: &mut HostProcess) -> io::Result<Stop> {
    healthy(host)?;
    let id = host
        .invoke(OPEN, None)
        .map_err(|_| io::Error::other("SDK open failed"))?;
    let pid = id
        .as_u64()
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| io::Error::other("missing SDK host identity"))?;
    host_pid(pid)?;
    kernel::bind(peer, pid)?;
    host_pid(pid)?;
    send(peer, b"sdk-blank")?;
    let mut fd = libc::pollfd {
        fd: peer.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    let end = Instant::now() + Duration::from_secs(8);
    loop {
        healthy(host)?;
        ensure(Instant::now() < end)?;
        // SAFETY: the peer remains open through this bounded poll.
        match unsafe { libc::poll(&mut fd, 1, 20) } {
            0 => continue,
            1 if fd.revents == libc::POLLIN => break,
            _ => return Err(io::Error::other("SDK control lost")),
        }
    }
    let mut packet = [0; 64];
    let len = peer.recv(&mut packet)?;
    host_pid(pid)?;
    if &packet[..len] == b"arm-loss" {
        // Only the outer, independent observer owns the experiment's
        // signalling handle. Never accept a PID or restart automatically.
        send(peer, b"sdk-armed")?;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            match host.tick() {
                HostTick::RestartExhausted => return Ok(Stop::Lost),
                HostTick::Healthy => std::thread::sleep(Duration::from_millis(10)),
                _ => return Err(io::Error::other("unexpected SDK restart")),
            }
        }
        return Err(io::Error::other("SDK loss was not detected"));
    }
    ensure(&packet[..len] == b"close")?;
    let closed = host
        .invoke(CLOSE, None)
        .map_err(|_| io::Error::other("SDK close failed"))?;
    ensure(closed.as_bool() == Some(true))?;
    healthy(host)?;
    Ok(Stop::Closed)
}

pub fn run(peer: &UnixDatagram) -> io::Result<()> {
    send(peer, b"desktop")?;
    expect(peer, b"open/sdk")?;
    pinned::check()?;
    ensure(fs::canonicalize(ROOT)? == Path::new(ROOT))?;
    let profile = ProfileRoot::prepare(ROOT).map_err(io::Error::other)?;
    let slug = PluginSlug::parse("tao-browser").map_err(io::Error::other)?;
    let original = generation(&profile)?;
    drop(PluginDataLease::try_acquire(&profile, &slug).map_err(io::Error::other)?);
    let config = HostSupervisorConfig {
        request_timeout: Duration::from_secs(30),
        heartbeat_timeout: Duration::from_secs(3),
        max_restarts: 0,
        ..Default::default()
    };
    let mut host = HostProcess::start_profiled(
        HostProfileConfig::new(profile.clone(), slug.clone(), original.clone()),
        MODULE,
        VERSION,
        Path::new(HOST),
        Path::new(IMAGES),
        &[OPEN.into(), CLOSE.into()],
        &[],
        config,
        None,
    )
    .map_err(|_| io::Error::other("SDK handshake failed"))?;
    let result = ensure(matches!(
        PluginDataLease::try_acquire(&profile, &slug),
        Err(LeaseError::Busy(LeaseKind::PluginData))
    ))
    .and_then(|()| session(peer, &mut host));
    host.stop_confirmed(Instant::now() + Duration::from_secs(5))
        .map_err(|_| io::Error::other("SDK teardown failed"))?;
    let stop = result?;
    ensure(host.state() == HostState::Stopped && generation(&profile)? == original)?;
    drop(PluginDataLease::try_acquire(&profile, &slug).map_err(io::Error::other)?);
    send(
        peer,
        match stop {
            Stop::Closed => b"sdk-reaped",
            Stop::Lost => b"sdk-lost",
        },
    )
}
