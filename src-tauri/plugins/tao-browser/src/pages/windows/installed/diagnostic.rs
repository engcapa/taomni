//! Independent blank-window protocol for an explicit, redeemed diagnostic.
//! The immutable runtime, responsible Job and signed launcher are shared with
//! ordinary browsing. No OSR driver or ordinary approval can enter this mode.
use super::{
    Census, Installed, Job, Runtime, Supervisor, append, failed,
    filter::{Boundary, Guard, Stage},
    job, path_str, receive, security, send, wire,
};
use crate::pages::{
    bootstrap::{self, Route},
    contexts::ordinary,
    windows::{Channels, Diagnostic},
};
use std::{
    fs, io,
    path::Path,
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};
use uuid::Uuid;
use zeroize::Zeroizing;

pub(super) fn blocked(host: &Installed) -> Option<&'static str> {
    if host.quarantined {
        return Some("browser-profile-quarantined");
    }
    if host.fixtures || (!cfg!(feature = "windows-cef-release") && host.peers.is_none()) {
        return Some("restricted-comparison");
    }
    if !security::interactive_host() {
        #[cfg(all(
            feature = "windows-cef-comparison",
            not(feature = "windows-cef-release")
        ))]
        security::token_probe::refused(&host.install);
        return Some("requires-interactive-user");
    }
    (!Guard::eligible(&host.install)).then_some("requires-packet-filter")
}

fn boundary(runtime: &Runtime) -> io::Result<MutexGuard<'_, Boundary>> {
    let layer = runtime
        .boundary
        .get()
        .ok_or_else(failed)?
        .lock()
        .map_err(|_| failed())?;
    layer.verify()?;
    Ok(layer)
}

fn disposable<'a>(host: &Installed, request: &Diagnostic<'a>) -> io::Result<&'a Path> {
    let context = request.context;
    let data = host
        .install
        .parent()
        .and_then(Path::parent)
        .ok_or_else(failed)?
        .join("data");
    let directory = context.root().parent().ok_or_else(failed)?;
    let id = directory
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(failed)?;
    let key = Uuid::parse_str(id).map_err(|_| failed())?;
    if key.to_string() != id
        || key.get_version_num() != 4
        || key.get_variant() != uuid::Variant::RFC4122
        || directory != data.join("volatile").join(id)
        || !ordinary(directory)
        || context.root() != directory.join("cef")
        || !context.admits(request.owner, true)
        || context.cache().is_some()
        || context.relay.is_some()
        || fs::read_dir(context.root())?.next().is_some()
    {
        return Err(failed());
    }
    Ok(directory)
}

fn current(host: &Installed, request: &Diagnostic<'_>) -> bool {
    request.control.current()
        && host.current(request.owner.generation)
        && request.context.admits(request.owner, true)
}

fn challenge(
    job: &Job,
    channels: &mut Channels,
    request: &Diagnostic<'_>,
    until: Instant,
) -> io::Result<()> {
    if wire::byte(&mut channels.control, until)? != b'J'
        || job.verify_pipe(&channels.control)? != channels.pid
        || job.verify_pipe(&channels.session)? != channels.pid
    {
        return Err(failed());
    }
    // Both local, non-inherited byte pipes must terminate at the enrolled
    // image. The challenge is unrelated to the Core grant or any credential.
    let mut proof = Zeroizing::new([0u8; 96]);
    proof[..16].copy_from_slice(request.context.launch.as_bytes());
    for slot in proof[16..].chunks_exact_mut(16) {
        slot.copy_from_slice(Uuid::new_v4().as_bytes());
    }
    send(&mut channels.session, proof.as_slice())?;
    for expected in proof.iter() {
        if wire::byte(&mut channels.control, until)? != *expected {
            return Err(failed());
        }
    }
    if !request.control.current() || !request.context.admits(request.owner, true) {
        return Err(failed());
    }
    send(&mut channels.control, b"K")
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Phase {
    Network,
    Graphics,
    Warning,
    Running,
    Stopping,
    Draining,
}

impl Phase {
    fn next(self, tag: u8) -> io::Result<Self> {
        match (self, tag) {
            (Self::Network, b'U') => Ok(Self::Graphics),
            (Self::Graphics, b'H') => Ok(Self::Warning),
            (Self::Warning, b'D') => Ok(Self::Running),
            (Self::Running | Self::Stopping, b'F') => Ok(Self::Draining),
            _ => Err(failed()),
        }
    }
}

#[derive(Default)]
struct Intents([u32; 4]);

impl Intents {
    const ROLES: &'static [u8] = b"gnsr";

    fn record(&mut self, tag: u8) -> io::Result<()> {
        let i = Self::ROLES
            .iter()
            .position(|r| *r == tag)
            .ok_or_else(failed)?;
        let count = self.0[i].checked_add(1).ok_or_else(failed)?;
        if i < 2 && count != 1 {
            return Err(failed());
        }
        self.0[i] = count;
        Ok(())
    }

    fn complete(&self, census: &Census) -> bool {
        self.0[0] == 1
            && self.0[1] == 1
            && self.0[3] > 0
            && self.0.iter().sum::<u32>() as usize == census.observed.len()
            && Self::ROLES.iter().zip(self.0).all(|(tag, expected)| {
                census.observed.values().filter(|&role| role == tag).count() == expected as usize
            })
    }
}

struct Watch<'a> {
    runtime: &'a Runtime,
    root: &'a Path,
    census: Census,
    intents: Intents,
    phase: Phase,
}

impl Watch<'_> {
    fn audit(&mut self, gpu: bool) -> io::Result<()> {
        let layer = boundary(self.runtime)?;
        self.census.diagnostic(self.runtime, self.root, &layer, gpu)
    }

    fn admit(&mut self, event: u8, request: &Diagnostic<'_>) -> io::Result<()> {
        let phase = self.phase.next(event)?;
        if self.intents.0[1] != 1
            || (event != b'U' && self.intents.0[0] != 1)
            || (event == b'D' && self.intents.0[3] == 0)
        {
            return Err(failed());
        }
        // No traffic is possible while the corresponding service tokens
        // and hardware modules are being installed and independently read.
        let deadline = Instant::now() + Duration::from_secs(4);
        loop {
            if !request.control.current() || !request.context.admits(request.owner, true) {
                return Err(failed());
            }
            if self.audit(event != b'U').is_ok()
                && (event != b'D' || self.intents.complete(&self.census))
            {
                break;
            }
            if Instant::now() >= deadline {
                return Err(io::ErrorKind::TimedOut.into());
            }
            thread::sleep(Duration::from_millis(8));
        }
        if phase == Phase::Running {
            boundary(self.runtime)?.transition(self.runtime, Stage::Visible)?;
        }
        self.phase = phase;
        Ok(())
    }

    fn revoke(&mut self) -> io::Result<()> {
        if self.phase == Phase::Running {
            boundary(self.runtime)?.transition(self.runtime, Stage::Retired)?;
            self.phase = Phase::Stopping;
        }
        Ok(())
    }

    fn monitor(
        &mut self,
        job: &Job,
        channels: &mut Channels,
        host: &Installed,
        request: &Diagnostic<'_>,
    ) -> io::Result<()> {
        let mut deadline = Some(Instant::now() + Duration::from_secs(18));
        let mut audited = Instant::now();
        let mut pending = None;
        loop {
            if deadline.is_some_and(|end| Instant::now() >= end) {
                return Err(io::ErrorKind::TimedOut.into());
            }
            if !current(host, request) && !matches!(self.phase, Phase::Stopping | Phase::Draining) {
                if self.phase != Phase::Running {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                self.revoke()?;
                send(&mut channels.session, b"!")?;
                deadline = Some(Instant::now() + Duration::from_secs(5));
            }
            if self.phase == Phase::Draining {
                return match wire::byte(&mut channels.control, deadline.ok_or_else(failed)?)? {
                    b'Q' if self.intents.complete(&self.census) => Ok(()),
                    _ => Err(failed()),
                };
            }
            match receive(&mut channels.control)? {
                Some(tag @ (b'U' | b'H' | b'D')) => {
                    self.admit(tag, request)?;
                    if !current(host, request)
                        || job.verify_pipe(&channels.control)? != channels.pid
                    {
                        return Err(failed());
                    }
                    send(&mut channels.control, &[tag])?;
                    if tag == b'D' {
                        request.control.verified();
                        deadline = None;
                        audited = Instant::now();
                    }
                }
                Some(b'F') => {
                    let next = self.phase.next(b'F')?;
                    self.revoke()?;
                    if !self.intents.complete(&self.census) {
                        return Err(failed());
                    }
                    self.phase = next;
                    send(&mut channels.control, b"F")?;
                    deadline = Some(Instant::now() + Duration::from_secs(5));
                }
                Some(tag) => {
                    self.intents.record(tag)?;
                    if self.phase == Phase::Running {
                        pending.get_or_insert_with(Instant::now);
                    }
                }
                None => thread::sleep(Duration::from_millis(8)),
            }
            if self.phase == Phase::Running
                && (pending.is_some() || audited.elapsed() >= Duration::from_millis(45))
            {
                self.audit(true)?;
                if self.intents.complete(&self.census) {
                    pending = None;
                } else if pending.get_or_insert_with(Instant::now).elapsed()
                    > Duration::from_millis(900)
                {
                    return Err(failed());
                }
                audited = Instant::now();
            }
        }
    }
}

pub(super) fn run(host: &Installed, request: Diagnostic<'_>) -> io::Result<()> {
    if blocked(host).is_some() || !current(host, &request) || !host.permits(request.network) {
        return Err(failed());
    }
    let directory = disposable(host, &request)?;
    let route = Route::resolve(request.network, None)?;
    let mut packet = bootstrap::Launch {
        owner: request.owner,
        context: request.context,
        route,
        destination: None,
    }
    .packet()?;
    let mut job = Job::new()?;
    let runtime = Arc::new(Runtime::create(
        &host.index,
        &host.install,
        directory,
        host.generation,
        request.context.runtime_nonce()?,
    )?);
    append(&mut packet, path_str(&job::local_name(&runtime.startup)?)?)?;
    // WFP blocks every outbound protocol before even the suspended process
    // exists. Its owner remains pinned by the Job through all failure paths.
    runtime
        .boundary
        .set(Mutex::new(Boundary::sealed(&runtime, route)?))
        .map_err(|_| failed())?;
    if !current(host, &request) {
        return runtime_retire(runtime);
    }
    job.hold(runtime.clone())?;
    let result: io::Result<Census> = (|| {
        let mut channels = job.launch_installed(&runtime)?;
        let mut watch = Watch {
            runtime: &runtime,
            root: request.context.root(),
            census: Census::new(job.observation_handle()?, channels.pid),
            intents: Intents::default(),
            phase: Phase::Network,
        };
        let until = Instant::now() + Duration::from_secs(5);
        wire::exchange(&mut channels.control, &packet, true, until)?;
        if !current(host, &request) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        challenge(&job, &mut channels, &request, until)?;
        let result = watch.monitor(&job, &mut channels, host, &request);
        watch.revoke()?;
        result?;
        Ok(watch.census)
    })();
    let drained = if result.is_ok() {
        job.finish()
    } else {
        job.abort()
    };
    if drained.is_err() {
        request.context.quarantine();
        return Err(failed());
    }
    let verified = match result {
        Ok(census) if job.exit_code()? == 0 => census.complete(),
        Err(error) if error.kind() == io::ErrorKind::Interrupted && !request.control.current() => {
            Ok(())
        }
        _ => Err(failed()),
    };
    runtime_retire(runtime)?;
    verified
}

fn runtime_retire(runtime: Arc<Runtime>) -> io::Result<()> {
    Arc::try_unwrap(runtime).map_err(|_| failed())?.retire()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regular_gates_and_out_of_order_receipts_never_release_a_diagnostic() {
        let mut phase = Phase::Network;
        for expected in b"UHDF" {
            for tag in b"NGCQXUHDF" {
                assert_eq!(phase.next(*tag).is_ok(), tag == expected);
            }
            phase = phase.next(*expected).unwrap();
        }
        assert_eq!(phase, Phase::Draining);
        assert!(phase.next(b'D').is_err());
        assert_eq!(Phase::Stopping.next(b'F').unwrap(), Phase::Draining);
    }

    #[test]
    fn only_valid_isolated_service_intents_are_possible() {
        let mut intents = Intents::default();
        for tag in b"gnsrr" {
            intents.record(*tag).unwrap();
        }
        for tag in b"gnzavQNGCD" {
            assert!(intents.record(*tag).is_err());
        }
        assert_eq!(intents.0, [1, 1, 1, 2]);
    }
}
