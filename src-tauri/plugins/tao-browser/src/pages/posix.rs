//! A single native CEF process group per SDK profile lease. The browser
//! receives only private pipes, a fixed relay and a bounded control stream.
use super::{EngineLease, Platform, contexts::Context};
use crate::{
    egress::{self, AppPolicy},
    runtime::Owner,
    session::driver::Driver,
};
use std::{
    io::{self, Write},
    os::unix::{io::AsRawFd, net::UnixStream, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};
use taomni_browser_routing::{portable::Network, public_web};
use taomni_egress_forwarder::{LocalProxyForwarder, Route};
use taomni_plugin_api::{ErrorCode, RpcError};
use url::Url;
use uuid::Uuid;

#[cfg(target_os = "macos")]
const ENTRY: &str = "runtime/tao_browser.app/Contents/MacOS/tao_browser";
#[cfg(target_os = "linux")]
const ENTRY: &str = "runtime/tao_browser";

fn invalid() -> io::Error {
    io::Error::other("browser-posix-admission")
}

struct Installed {
    generation: Uuid,
    entry: PathBuf,
}

fn path(value: &Path) -> io::Result<&str> {
    if !value.is_absolute() || value.canonicalize()? != value {
        return Err(invalid());
    }
    value.to_str().ok_or_else(invalid)
}

pub fn serve_installed() -> io::Result<()> {
    crate::serve_factory(true, |generation, root| {
        let profile = root.canonicalize()?;
        if generation.is_nil()
            || !(profile.ends_with("com.taomni.app") || profile.ends_with("com.taomni.app.qa"))
        {
            return Err(invalid());
        }
        let install = profile
            .join("plugins/tao-browser/versions")
            .join(env!("CARGO_PKG_VERSION"));
        let entry = install.join(ENTRY);
        if std::env::current_exe()?.canonicalize()? != install.join("taomni-plugin-tao-browser")
            || !entry.is_file()
            || entry.canonicalize()? != entry
        {
            return Err(invalid());
        }
        Ok(Some(Arc::new(Installed { generation, entry })))
    })
}

fn text(pipe: &mut UnixStream, value: &str) -> io::Result<()> {
    if value.len() > 8192 || value.contains('\0') {
        return Err(invalid());
    }
    pipe.write_all(&(value.len() as u32).to_le_bytes())?;
    pipe.write_all(value.as_bytes())
}

struct Lease {
    child: Option<Child>,
    control: UnixStream,
    relay: LocalProxyForwarder,
    generation: Uuid,
}

impl EngineLease for Lease {
    fn current(&self) -> bool {
        self.child.is_some() && self.control.take_error().is_ok_and(|err| err.is_none())
    }

    fn reserve(&mut self, id: u32, owner: &Owner, url: &Url) -> io::Result<()> {
        if !self.current()
            || id == 0
            || owner.generation != self.generation
            || !public_web::accepts(url)
        {
            return Err(invalid());
        }
        self.control.write_all(&id.to_le_bytes())?;
        text(&mut self.control, url.as_str())
    }

    fn terminate_and_wait(&mut self) -> io::Result<()> {
        let Some(mut child) = self.child.take() else {
            return Ok(());
        };
        let _ = self.control.shutdown(std::net::Shutdown::Both);
        let group = -(child.id() as libc::pid_t);
        // A new group is created for every launch. Keep its leader unreaped
        // while signalling so the number cannot be recycled under this lease.
        let until = Instant::now() + Duration::from_millis(500);
        loop {
            if let Some(status) = child.try_wait()? {
                if !status.success() {
                    return Err(invalid());
                }
                return Ok(());
            }
            if Instant::now() >= until {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        // SAFETY: group is the negative PID of our own unreaped leader.
        unsafe {
            libc::kill(group, libc::SIGKILL);
        }
        child.wait()?;
        Err(invalid())
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let _ = self.terminate_and_wait();
    }
}

impl Platform for Installed {
    fn current(&self, generation: Uuid) -> bool {
        generation == self.generation
    }

    fn route(&self, network: &Network) -> Result<&'static str, RpcError> {
        match egress::resolve(network, || AppPolicy::Unavailable) {
            Ok(Route::Direct) => Ok("direct"),
            Ok(Route::Proxy { .. }) => Ok("proxy"),
            Err(reason) => Err(RpcError::new(ErrorCode::InvalidState, reason)),
        }
    }

    fn start(
        &self,
        owner: &Owner,
        destination: &Url,
        network: &Network,
        context: &Context,
    ) -> io::Result<(Driver, Box<dyn EngineLease>)> {
        if !self.current(owner.generation)
            || !context.current()
            || !public_web::accepts(destination)
            || self.entry.canonicalize()? != self.entry
        {
            return Err(invalid());
        }
        let route = egress::resolve(network, || AppPolicy::Unavailable).map_err(|_| invalid())?;
        let relay = LocalProxyForwarder::for_public_web(&route).map_err(|_| invalid())?;
        let (control, peer) = UnixStream::pair()?;
        control.set_write_timeout(Some(Duration::from_secs(2)))?;
        let fd = peer.as_raw_fd();
        let mut command = Command::new(&self.entry);
        command
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .current_dir(self.entry.parent().ok_or_else(invalid)?)
            .env_clear();
        for name in [
            "HOME",
            "LANG",
            "TMPDIR",
            "XDG_RUNTIME_DIR",
            "DISPLAY",
            "WAYLAND_DISPLAY",
        ] {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        // SAFETY: only async-signal-safe descriptor operations after fork.
        // All remaining socket descriptors carry CLOEXEC.
        unsafe {
            command.pre_exec(move || {
                if libc::dup2(fd, 3) < 0 || libc::fcntl(3, libc::F_SETFD, 0) < 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = command.spawn()?;
        drop(peer);
        let output = child.stdout.take().ok_or_else(invalid)?;
        let input = child.stdin.take().ok_or_else(invalid)?;
        let mut lease = Lease {
            child: Some(child),
            control,
            relay,
            generation: owner.generation,
        };
        let result = (|| {
            let stream = &mut lease.control;
            stream.write_all(
                &u32::try_from(owner.route_revision)
                    .map_err(|_| invalid())?
                    .to_le_bytes(),
            )?;
            stream.write_all(&lease.relay.addr().port().to_le_bytes())?;
            text(stream, path(context.root())?)?;
            text(stream, context.cache().map(path).transpose()?.unwrap_or(""))?;
            let auth = lease.relay.token();
            for field in [&auth.realm, &auth.username, &auth.password] {
                text(stream, field)?;
            }
            lease.reserve(1, owner, destination)?;
            Driver::attach(owner.clone(), output, input, Instant::now())
        })();
        match result {
            Ok(driver) => Ok((driver, Box::new(lease))),
            Err(err) => {
                if lease.terminate_and_wait().is_err() {
                    context.quarantine();
                }
                Err(err)
            }
        }
    }
}
