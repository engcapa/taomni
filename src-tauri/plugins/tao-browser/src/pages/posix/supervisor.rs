//! One supervisor thread owns launch, child reaping and the final verdict.
//! Linux PR_SET_PDEATHSIG follows the creating thread, never the tab that
//! happened to start a shared engine.
use super::{Installed, failed, inventory::Runtime, observation::Observation, system};
use crate::{
    pages::{
        EngineLease,
        bootstrap::{self, Launch, Route},
        contexts::Context,
        diagnostics::Control,
    },
    runtime::Owner,
    session::driver::Driver,
};
use std::{
    io::{self, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{net::UnixStream, process::CommandExt},
    },
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use taomni_browser_routing::portable::Network;
use taomni_egress_forwarder::LocalProxyForwarder;
use url::Url;
use zeroize::Zeroizing;

const START: Duration = Duration::from_secs(23);
const END: Duration = Duration::from_secs(6);
const POLL: Duration = Duration::from_millis(15);

#[derive(Default)]
struct State {
    verified: AtomicBool,
    closed_census: AtomicBool,
    retired: AtomicBool,
    issued: std::sync::atomic::AtomicU32,
    revoked: AtomicBool,
    failed: AtomicBool,
}

struct Prepared {
    packet: Vec<u8>,
    proof: Option<Zeroizing<[u8; 96]>>,
    display: system::Display,
    route: Route,
    context: Context,
    runtime: Runtime,
    observation: Observation,
    diagnostic: bool,
    restricted: bool,
    mandatory: Option<LocalProxyForwarder>,
    #[cfg(target_os = "macos")]
    diagnostic_relay: Option<system::DiagnosticRelay>,
}

struct Pipes {
    control: UnixStream,
    input: ChildStdin,
    output: ChildStdout,
}

struct Lease {
    state: Arc<State>,
    worker: Option<JoinHandle<io::Result<()>>>,
    control: UnixStream,
    first: Owner,
    scope: bootstrap::WebScope,
    last: u32,
}

impl EngineLease for Lease {
    fn retirement_verified(&self) -> bool {
        self.worker.is_none() && self.state.retired.load(Ordering::Acquire)
    }
    fn current(&self) -> bool {
        !self.state.failed.load(Ordering::Acquire)
            && !self.state.revoked.load(Ordering::Acquire)
            && self.worker.as_ref().is_some_and(|w| !w.is_finished())
    }
    fn sandbox_verified(&self) -> bool {
        self.current() && self.state.verified.load(Ordering::Acquire)
    }
    fn reserve(&mut self, id: u32, owner: &Owner, destination: &Url) -> io::Result<()> {
        let until = Instant::now() + Duration::from_secs(5);
        while !self.sandbox_verified() && self.current() && Instant::now() < until {
            thread::sleep(POLL);
        }
        if !self.sandbox_verified()
            || self.last.checked_add(1) != Some(id)
            || self.first.identity != owner.identity
            || self.first.route_revision != owner.route_revision
            || self.first.host != owner.host
            || self.first.generation != owner.generation
            || crate::profile::page_web(destination.as_str()).is_err()
        {
            return Err(failed());
        }
        self.control
            .write_all(&bootstrap::reserve(id, destination, self.scope)?)?;
        self.state.issued.store(id, Ordering::Release);
        self.last = id;
        Ok(())
    }
    fn terminate_and_wait(&mut self) -> io::Result<()> {
        self.state.revoked.store(true, Ordering::Release);
        self.worker
            .take()
            .ok_or_else(failed)?
            .join()
            .map_err(|_| failed())?
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        if self.worker.is_some() {
            let _ = self.terminate_and_wait();
        }
    }
}

fn restricted_egress(
    network: &Network,
    context: &Context,
) -> io::Result<(Route, Option<LocalProxyForwarder>)> {
    if let Some(relay) = context.relay.as_deref() {
        return Ok((Route::resolve(network, Some(relay))?, None));
    }
    let exit = crate::egress::resolve(network, || crate::egress::AppPolicy::Unavailable)
        .map_err(|_| failed())?;
    let proxy = match bootstrap::WebScope::for_transport(true) {
        bootstrap::WebScope::Browser => LocalProxyForwarder::for_browser_web(&exit),
        bootstrap::WebScope::PublicControl => LocalProxyForwarder::for_public_web(&exit),
    }
    .map_err(|_| failed())?;
    Ok((Route::AuthenticatedRelay(proxy.addr().port()), Some(proxy)))
}

impl Prepared {
    fn new(
        install: &Installed,
        owner: &Owner,
        context: &Context,
        network: &Network,
        destination: Option<&Url>,
    ) -> io::Result<Self> {
        let diagnostic = destination.is_none();
        // An independent, explicitly confirmed launch never inherits the
        // ordinary session's relay credentials, driver or private cache.
        if diagnostic
            && (install.comparison
                || context.relay.is_some()
                || context.cache().is_some()
                || !context.admits(owner, true))
        {
            return Err(failed());
        }
        let restricted = install.restricted && !diagnostic;
        #[cfg(target_os = "macos")]
        let diagnostic_relay = diagnostic
            .then(|| system::DiagnosticRelay::bind(network))
            .transpose()?;
        let (route, mandatory) = if restricted {
            restricted_egress(network, context)?
        } else {
            let route = if diagnostic {
                #[cfg(target_os = "macos")]
                let route = diagnostic_relay.as_ref().ok_or_else(failed)?.route();
                #[cfg(target_os = "linux")]
                let route = Route::resolve(network, None)?;
                route
            } else {
                Route::resolve(network, context.relay.as_deref())?
            };
            (route, None)
        };
        let launch = Launch {
            owner,
            context,
            route,
            destination,
        };
        let packet = if restricted {
            launch.restricted()?
        } else {
            launch.packet()?
        };
        let proof = context
            .relay
            .is_some()
            .then(|| launch.proof())
            .transpose()?;
        let proof = if let Some(proxy) = &mandatory {
            Some(bootstrap::token_proof(proxy.token())?)
        } else {
            proof
        };
        let display = install.display.as_ref().map_err(|_| failed())?.clone();
        let observation = Observation::create(&install.data)?;
        let runtime = Runtime::stage(&install.inventory, context, owner.generation, diagnostic)?;
        Ok(Self {
            packet,
            proof,
            display,
            route,
            context: context.clone(),
            runtime,
            observation,
            diagnostic,
            restricted,
            mandatory,
            #[cfg(target_os = "macos")]
            diagnostic_relay,
        })
    }

    fn spawn(&self, channel: &UnixStream) -> io::Result<Child> {
        let mut command = Command::new(self.runtime.image(self.diagnostic));
        let home = super::super::contexts::directory(self.context.root(), ".home")?;
        let temp = super::super::contexts::directory(self.context.root(), ".temp")?;
        command
            .current_dir(&self.runtime.base)
            .env_clear()
            .env("HOME", &home)
            .env("TMPDIR", &temp)
            .env("PATH", "/usr/bin:/bin")
            .env("LANG", "en_US.UTF-8")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        self.display.configure(&mut command)?;
        let control = channel.as_raw_fd();
        let lock = self.runtime.lock.as_raw_fd();
        if [control, lock]
            .iter()
            .any(|fd| *fd < 3 || matches!(fd, 202 | 203))
        {
            return Err(failed());
        }
        // SAFETY: the dedicated thread keeps both source descriptors open
        // through spawn. Only async-signal-safe syscalls run after fork.
        unsafe {
            command.pre_exec(move || {
                libc::umask(0o077);
                if libc::dup2(control, 202) != 202 || libc::dup2(lock, 203) != 203 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        command.spawn()
    }

    fn run(
        mut self,
        state: &State,
        ready: Option<SyncSender<io::Result<Pipes>>>,
        diagnostic: Option<&Control>,
    ) -> io::Result<()> {
        let mut child = None;
        let mut guard = None;
        let result = (|| {
            let (mut socket, peer) = UnixStream::pair()?;
            socket.set_read_timeout(Some(START))?;
            socket.set_write_timeout(Some(Duration::from_secs(2)))?;
            self.observation.bind(&self.runtime.base)?;
            child = Some(self.spawn(&peer)?);
            drop(peer);
            let process = child.as_mut().ok_or_else(failed)?;
            self.observation
                .attach(process.stderr.take().ok_or_else(failed)?)?;
            self.observation.at("handshake");
            let mut tag = [0];
            socket.read_exact(&mut tag)?;
            if tag != *b"B" {
                return Err(failed());
            }
            socket.write_all(&self.packet)?;
            let mut ids = [0u8; 96];
            socket.read_exact(&mut ids)?;
            if ids != self.packet[28..124] {
                return Err(failed());
            }
            self.observation.at("isolation");
            guard = Some(system::Guard::attach(
                &socket,
                self.route,
                process.id(),
                &self.runtime.base,
                self.diagnostic,
                self.restricted,
            )?);
            #[cfg(target_os = "macos")]
            if self.diagnostic {
                if !diagnostic.is_some_and(Control::current)
                    || !self.context.current()
                    || self.proof.is_some()
                    || self.mandatory.is_some()
                    || !guard.as_ref().is_some_and(system::Guard::current)
                {
                    return Err(failed());
                }
                // Release only the fresh diagnostic image bound to this
                // control stream. There is no command-line launch token.
                socket.write_all(self.context.launch.as_bytes())?;
            }
            self.observation.at("bootstrap");
            socket.set_read_timeout(Some(POLL))?;
            self.monitor(
                &mut socket,
                process,
                guard.as_mut().ok_or_else(failed)?,
                state,
                ready,
                diagnostic,
            )
        })();
        if result.is_err() {
            state.failed.store(true, Ordering::Release);
        }
        // Revoke forwarding before signalling the process tree. Even a
        // failed admission must drain the exact launch before releasing data.
        #[cfg(target_os = "macos")]
        drop(self.diagnostic_relay.take());
        let boundary = guard.as_mut().map(system::Guard::finish).transpose();
        let denied = self
            .mandatory
            .take()
            .is_some_and(|relay| relay.denied_origin());
        let exit = child
            .map(|mut child| system::reap(&mut child, result.is_ok(), END))
            .transpose();
        let status = exit.as_ref().ok().copied().flatten().flatten();
        let mut retired = false;
        let retirement = if exit.is_err() || system::verify_retired(&self.runtime.base).is_err() {
            Err(io::Error::other("browser-engine-not-retired"))
        } else {
            self.runtime.retire()
        };
        if retirement.is_err() {
            self.context.quarantine();
        } else {
            retired = true;
            // Record only an observed child exit, independently checked
            // process census and successful authenticated runtime removal.
            // This is never a successful shutdown or a lease release.
            #[cfg(target_os = "linux")]
            if exit.as_ref().is_ok_and(Option::is_some) {
                self.context.private_engine_reaped();
            }
        }
        let evidence = boundary.as_ref().ok().cloned().flatten();
        // 78 records a failed CEF teardown, never a successful session.
        // Releasing its profile requires independent proof of every page,
        // child, network boundary, runtime directory and the actual exit.
        let release = status == Some(78)
            && !self.diagnostic
            && retired
            && !denied
            && evidence.is_some()
            && state.verified.load(Ordering::Acquire)
            && state.closed_census.load(Ordering::Acquire);
        let verdict = (|| {
            result?;
            retirement?;
            boundary?;
            if denied {
                return Err(io::Error::other("browser-unexpected-egress"));
            }
            if exit? != Some(Some(0)) {
                return Err(io::Error::other("browser-abnormal-exit"));
            }
            Ok(())
        })();
        self.observation.finish(
            self.diagnostic,
            state.verified.load(Ordering::Acquire),
            verdict.as_ref().err(),
            status,
            retired,
            evidence,
        )?;
        state.retired.store(release, Ordering::Release);
        verdict
    }

    fn monitor(
        &mut self,
        socket: &mut UnixStream,
        child: &mut Child,
        guard: &mut system::Guard,
        state: &State,
        mut ready: Option<SyncSender<io::Result<Pipes>>>,
        diagnostic: Option<&Control>,
    ) -> io::Result<()> {
        let mut admitted = false;
        let mut ending = None;
        let mut retiring = false;
        #[cfg(all(target_os = "linux", feature = "linux-namespace-comparison"))]
        let mut gpu_keeper = None;
        let mut last = Instant::now();
        let until = Instant::now() + START;
        let mut closed = 0u32;
        loop {
            self.observation.drain();
            let verified = state.verified.load(Ordering::Acquire);
            if !self.context.current()
                || !guard.current()
                || self.context.relay.as_ref().is_some_and(|r| !r.current())
                || !verified && Instant::now() > until
                || ending.is_some_and(|time| Instant::now() >= time)
            {
                return Err(failed());
            }
            if ending.is_none()
                && (state.revoked.load(Ordering::Acquire)
                    || diagnostic.is_some_and(|c| !c.current()))
            {
                if self.diagnostic {
                    #[cfg(target_os = "macos")]
                    drop(self.diagnostic_relay.take());
                    socket.write_all(b"Q")?;
                }
                ending = Some(Instant::now() + END);
            }
            let mut event = [0];
            match socket.read(&mut event) {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock
                            | io::ErrorKind::TimedOut
                            | io::ErrorKind::Interrupted
                    ) =>
                {
                    ()
                }
                Ok(1) if retiring => {
                    if event[0] != b'Q' {
                        return Err(failed());
                    }
                    guard.complete(closed)?;
                    #[cfg(all(target_os = "linux", feature = "linux-namespace-comparison"))]
                    if !self.diagnostic {
                        guard.await_gpu_keeper(
                            gpu_keeper.as_ref().ok_or_else(failed)?,
                            ending.ok_or_else(failed)?,
                        )?;
                        if !self.context.current() {
                            return Err(failed());
                        }
                        socket.write_all(b"Q")?;
                    }
                    return Ok(());
                }
                Ok(0)
                    if !self.diagnostic
                        && verified
                        && closed == state.issued.load(Ordering::Acquire) =>
                {
                    // FinishSession can fail after all C callbacks, before
                    // the final Q. Never synthesize Q or a passing receipt.
                    guard.complete(closed)?;
                    state.closed_census.store(true, Ordering::Release);
                    return Err(io::Error::other("browser-missing-shutdown"));
                }
                Ok(1) => match event[0] {
                    b'A' if !admitted => {
                        self.observation.at("context");
                        guard.context()?;
                        socket.write_all(b"A")?;
                        if let Some(token) = self.proof.take() {
                            socket.write_all(&*token)?;
                        }
                        admitted = true;
                        if let Some(tx) = ready.take() {
                            let pipes = Pipes {
                                control: socket.try_clone()?,
                                input: child.stdin.take().ok_or_else(failed)?,
                                output: child.stdout.take().ok_or_else(failed)?,
                            };
                            tx.send(Ok(pipes)).map_err(|_| failed())?;
                        }
                    }
                    tag @ (b'R' | b'D')
                        if admitted && !verified && (tag == b'D') == self.diagnostic =>
                    {
                        self.observation.at("census");
                        guard.activate()?;
                        #[cfg(target_os = "macos")]
                        if self.diagnostic {
                            if !diagnostic.is_some_and(Control::current) || !self.context.current()
                            {
                                return Err(failed());
                            }
                            self.diagnostic_relay
                                .as_ref()
                                .ok_or_else(failed)?
                                .activate(guard)?;
                        }
                        socket.write_all(&[tag])?;
                        state.verified.store(true, Ordering::Release);
                        self.observation.at("live");
                        if let Some(control) = diagnostic {
                            control.verified();
                        }
                    }
                    b'E' if admitted => (),
                    b'C' if admitted && !self.diagnostic => {
                        closed = closed.checked_add(1).ok_or_else(failed)?
                    }
                    b'F' if verified && closed == state.issued.load(Ordering::Acquire) => {
                        self.observation.at("shutdown");
                        // All pages have closed. Keep the packet boundary
                        // intact but expect child processes to begin exiting.
                        guard.complete(closed)?;
                        #[cfg(all(target_os = "linux", feature = "linux-namespace-comparison"))]
                        if !self.diagnostic {
                            gpu_keeper = Some(guard.pin_gpu_keeper()?);
                        }
                        ending.get_or_insert_with(|| Instant::now() + END);
                        retiring = true;
                        socket.write_all(b"F")?;
                    }
                    tag @ (b'g' | b'z' | b'n' | b's' | b'r' | b'a' | b'v') => guard.intent(tag)?,
                    _ => return Err(failed()),
                },
                _ => return Err(failed()),
            }
            if verified && !retiring && last.elapsed() >= Duration::from_millis(45) {
                guard.audit()?;
                last = Instant::now();
            }
        }
    }
}

pub(super) fn normal(
    install: &Installed,
    owner: &Owner,
    context: &Context,
    network: &Network,
    url: &Url,
) -> io::Result<(Driver, Box<dyn EngineLease>)> {
    let launch = Prepared::new(install, owner, context, network, Some(url))?;
    let (tx, rx) = mpsc::sync_channel(1);
    let state = Arc::new(State::default());
    state.issued.store(1, Ordering::Release);
    let watch = state.clone();
    let worker = thread::Builder::new()
        .name("browser-supervisor".into())
        .spawn(move || {
            let result = launch.run(&watch, Some(tx.clone()), None);
            if let Err(e) = &result {
                let _ = tx.try_send(Err(io::Error::other(e.to_string())));
            }
            result
        })?;
    let pipes = match rx.recv_timeout(START) {
        Ok(Ok(pipes)) => pipes,
        other => {
            state.revoked.store(true, Ordering::Release);
            let _ = worker.join();
            return Err(other.ok().and_then(Result::err).unwrap_or_else(failed));
        }
    };
    let lease = Lease {
        state,
        worker: Some(worker),
        control: pipes.control,
        first: owner.clone(),
        scope: bootstrap::WebScope::for_transport(install.restricted),
        last: 1,
    };
    let driver = Driver::attach(owner.clone(), pipes.output, pipes.input, Instant::now())?;
    Ok((driver, Box::new(lease)))
}

pub(super) fn diagnose(
    install: &Installed,
    owner: &Owner,
    context: &Context,
    network: &Network,
    control: &Control,
) -> io::Result<()> {
    let launch = Prepared::new(install, owner, context, network, None)?;
    launch.run(&State::default(), None, Some(control))
}
