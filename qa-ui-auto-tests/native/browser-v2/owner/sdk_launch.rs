//! Exercise the shipping RPC supervisor in the isolated desktop only.
//! The test build has no path from the renderer to this module.
use super::{activation, ensure, kernel, pinned};
use sha2::{Digest, Sha256};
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

#[cfg(all(not(qa_windowless), not(qa_sdk_switch)))]
const VERSION: &str = "0.0.3-qa.1";
#[cfg(all(qa_windowless, not(qa_cpu_view)))]
const VERSION: &str = "0.0.4-qa.1";
#[cfg(all(qa_windowless, qa_cpu_view))]
const VERSION: &str = "0.0.5-qa.1";
#[cfg(all(qa_cpu_view, not(qa_windowless)))]
compile_error!("CPU view requires the separate OSR build");
#[cfg(all(qa_sdk_switch, qa_windowless))]
compile_error!("the dual-version desktop selects its two modes independently");
const OPEN: &str = "cefqa/open";
const CLOSE: &str = "cefqa/close";
const ROOT: &str = "/home/qa/data/com.taomni.app.qa";
const IMAGES: &str = "/opt/input/images";
const HOST: &str = "/opt/input/images/taomni_cef_host_qa";

fn send(peer: &UnixDatagram, frame: &[u8]) -> io::Result<()> {
    ensure(peer.send(frame)? == frame.len())
}

#[cfg(not(qa_sdk_switch))]
fn expect(peer: &UnixDatagram, expected: &[u8]) -> io::Result<()> {
    let mut frame = [0; 64];
    let size = peer.recv(&mut frame)?;
    ensure(&frame[..size] == expected)
}

fn generation(root: &ProfileRoot) -> io::Result<ProfileGeneration> {
    read_generation(root).map(|(value, _)| value)
}

fn read_generation(root: &ProfileRoot) -> io::Result<(ProfileGeneration, String)> {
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
    let value = ProfileGeneration::parse(state["generation"].as_str().unwrap_or(""))
        .map_err(io::Error::other)?;
    let digest = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok((value, digest))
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

#[cfg(any(qa_windowless, qa_sdk_switch))]
fn inspect_view() -> io::Result<()> {
    // Read only the bounded, raw, post-invalidation blank frame. Never
    // decode an image, accept a path or trust dimensions from the engine.
    const SIZE: usize = 800 * 500 * 4;
    let path = Path::new("/opt/state/windowless.bgra");
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let original = file.metadata()?;
    ensure(
        original.is_file()
            && original.nlink() == 1
            && original.uid() == unsafe { libc::getuid() }
            && original.mode() & 0o7777 == 0o600
            && original.len() == SIZE as u64,
    )?;
    let mut frame = Vec::with_capacity(SIZE + 1);
    file.by_ref()
        .take((SIZE + 1) as u64)
        .read_to_end(&mut frame)?;
    ensure(frame.len() == SIZE && frame.iter().all(|byte| *byte == 255))?;
    for info in [file.metadata()?, fs::symlink_metadata(path)?] {
        ensure(
            info.dev() == original.dev()
                && info.ino() == original.ino()
                && info.len() == original.len()
                && info.nlink() == 1
                && info.ctime() == original.ctime()
                && info.ctime_nsec() == original.ctime_nsec(),
        )?;
    }
    Ok(())
}

fn healthy(host: &mut HostProcess) -> io::Result<()> {
    ensure(matches!(host.tick(), HostTick::Healthy) && host.state() == HostState::Running)
}

enum Stop {
    Closed,
    AwaitOpen,
    Lost,
}

fn session(
    peer: &UnixDatagram,
    host: &mut HostProcess,
    recovering: bool,
    version: &str,
) -> io::Result<Stop> {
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
    if version == "0.0.3-qa.1" {
        ensure(!Path::new("/opt/state/windowless.bgra").try_exists()?)?;
        send(peer, b"sdk-blank")?;
    } else {
        #[cfg(any(qa_windowless, qa_sdk_switch))]
        {
            inspect_view()?;
            send(peer, b"sdk-paint")?;
        }
        #[cfg(not(any(qa_windowless, qa_sdk_switch)))]
        return Err(io::Error::other("unexpected SDK paint"));
    }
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
    if !cfg!(qa_sdk_switch) && !recovering && &packet[..len] == b"arm-loss" {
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
    // Retire this process even if the window is to stay available.
    // The host only sees the same parameterless CLOSE RPC in both cases.
    let again = !cfg!(qa_sdk_switch) && !recovering && &packet[..len] == b"close/keep";
    ensure(again || &packet[..len] == b"close")?;
    let closed = host
        .invoke(CLOSE, None)
        .map_err(|_| io::Error::other("SDK close failed"))?;
    ensure(closed.as_bool() == Some(true))?;
    healthy(host)?;
    Ok(if again { Stop::AwaitOpen } else { Stop::Closed })
}

fn launch(
    peer: &UnixDatagram,
    active: &activation::Active,
    profile: &ProfileRoot,
    original: &ProfileGeneration,
    recovering: bool,
) -> io::Result<Stop> {
    let manifest = &active.manifest;
    #[cfg(qa_sdk_switch)]
    pinned::check_version(&manifest.version)?;
    #[cfg(not(qa_sdk_switch))]
    pinned::check()?;
    active.current()?;
    send(peer, b"sdk-verified")?;
    let (current, _stamp) = read_generation(profile)?;
    ensure(current == *original)?;
    #[cfg(qa_sdk_switch)]
    send(peer, format!("sdk-profile/{_stamp}").as_bytes())?;
    let slug = PluginSlug::parse(manifest.slug.clone()).map_err(io::Error::other)?;
    drop(PluginDataLease::try_acquire(profile, &slug).map_err(io::Error::other)?);
    let config = HostSupervisorConfig {
        request_timeout: Duration::from_secs(30),
        heartbeat_timeout: Duration::from_secs(3),
        max_restarts: 0,
        ..Default::default()
    };
    let mut host = HostProcess::start_profiled(
        HostProfileConfig::new(profile.clone(), slug.clone(), original.clone()),
        &manifest.id,
        &manifest.version,
        Path::new(HOST),
        Path::new(IMAGES),
        &manifest.commands.iter().cloned().collect::<Vec<_>>(),
        &manifest.permissions.iter().cloned().collect::<Vec<_>>(),
        config,
        None,
    )
    .map_err(|_| io::Error::other("SDK handshake failed"))?;
    let result = ensure(matches!(
        PluginDataLease::try_acquire(profile, &slug),
        Err(LeaseError::Busy(LeaseKind::PluginData))
    ))
    .and_then(|()| active.current())
    .and_then(|()| session(peer, &mut host, recovering, &manifest.version));
    host.stop_confirmed(Instant::now() + Duration::from_secs(5))
        .map_err(|_| io::Error::other("SDK teardown failed"))?;
    let stop = result?;
    active.current()?;
    ensure(host.state() == HostState::Stopped && generation(profile)? == *original)?;
    drop(PluginDataLease::try_acquire(profile, &slug).map_err(io::Error::other)?);
    send(
        peer,
        match stop {
            Stop::Closed => b"sdk-reaped",
            Stop::AwaitOpen => b"sdk-closed-ready",
            Stop::Lost => b"sdk-lost",
        },
    )?;
    Ok(stop)
}

pub fn run(peer: &UnixDatagram) -> io::Result<()> {
    send(peer, b"desktop")?;
    #[cfg(qa_sdk_switch)]
    let active = {
        let mut frame = [0; 64];
        let size = peer.recv(&mut frame)?;
        activation::Active::from_stage(&frame[..size])
            .map_err(|_| io::Error::other("SDK transition refused"))?
    };
    #[cfg(not(qa_sdk_switch))]
    let active = {
        expect(peer, b"open/sdk")?;
        activation::Active::read(VERSION).map_err(|_| io::Error::other("SDK activation failed"))?
    };
    ensure(fs::canonicalize(ROOT)? == Path::new(ROOT))?;
    let profile = ProfileRoot::prepare(ROOT).map_err(|_| io::Error::other("SDK profile failed"))?;
    let original = generation(&profile).map_err(|_| io::Error::other("SDK generation failed"))?;
    let stop = launch(peer, &active, &profile, &original, false)?;
    #[cfg(qa_sdk_switch)]
    ensure(matches!(stop, Stop::Closed))?;
    #[cfg(not(qa_sdk_switch))]
    if !matches!(stop, Stop::Closed) {
        // Require a distinct request after the controller has observed all
        // old pidfds exit. Never turn an ordinary close into error recovery.
        expect(
            peer,
            match stop {
                Stop::AwaitOpen => b"open/again",
                Stop::Lost => b"reopen/sdk",
                Stop::Closed => return Err(io::Error::other("SDK already retired")),
            },
        )?;
        active.current()?;
        let next = activation::Active::read(VERSION)
            .map_err(|_| io::Error::other("SDK reactivation failed"))?;
        active.current()?;
        ensure(generation(&profile)? == original)?;
        ensure(matches!(
            launch(peer, &next, &profile, &original, true)?,
            Stop::Closed
        ))?;
        active.current()?;
    }
    Ok(())
}
