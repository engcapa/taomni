//! Restricted, credential-free ACP v2 over stdio. The executable is the
//! only configurable program. No shell, model arguments, worktree, user
//! environment, shared home or inherited authorization handle is exposed.
//! The optional reviewed source bundle is published only after launch.
pub use super::pipes::Streams;
use super::{
    Result, job::Process, measure, pipes::ChildEnds, require, stage::Stage, token::Profile,
};
use std::{
    io,
    os::windows::io::{AsRawHandle, OwnedHandle},
    path::Path,
    sync::{Arc, Weak},
};

/// Only the owning desktop holds this capability. A request to terminate
/// does not prove exit. The actor still has to observe the empty Job and
/// remove its files and profile through Session::try_wait.
pub struct Revocation(OwnedHandle);

impl Revocation {
    pub fn request_stop(&self) {
        // SAFETY: this termination-only handle refers to the original
        // verified process, even if the operating system has reused its PID.
        unsafe {
            windows_sys::Win32::System::Threading::TerminateProcess(self.0.as_raw_handle(), 254);
        }
    }
}

pub struct Request<'a> {
    pub cli: &'a Path,
    pub cli_sha256: &'a str,
    pub version: &'a str,
    pub worker: &'a Path,
    pub worker_sha256: &'a str,
}

fn rejected(_: ()) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, "unverified ACP isolation")
}

/// The child has no running threads until the supervisor admits this
/// exact instance. Dropping it fences its whole job before ACL cleanup.
pub struct Suspended {
    inner: Session,
    streams: Streams,
}

/// Keep the process first so cancellation and failed startup stop the
/// kernel job before the executable files and profile are removed.
pub struct Session {
    process: Process,
    stage: Stage,
    profile: Profile,
    cleaned: bool,
    attempted_snapshot: bool,
    revocation: Option<Arc<Revocation>>,
}

impl Request<'_> {
    pub fn prepare(self, live: impl Fn() -> bool) -> io::Result<Suspended> {
        self.prepare_checked(live).map_err(rejected)
    }

    fn prepare_checked(self, live: impl Fn() -> bool) -> Result<Suspended> {
        require(cfg!(target_arch = "x86_64") && live())?;
        for path in [self.cli, self.worker] {
            require(
                path.is_absolute()
                    && path
                        .extension()
                        .is_some_and(|suffix| suffix.eq_ignore_ascii_case("exe"))
                    && path.to_str().is_some(),
            )?;
        }
        require(self.worker != self.cli && self.cli_sha256 != self.worker_sha256)?;
        let profile = Profile::new()?;
        let sid = profile.text()?;
        let mut stage = Stage::create(self.cli, &sid)?;
        // Pin the paired probe too. An altered CLI cannot claim a denial.
        stage.verify_cli(self.cli_sha256)?;
        let evidence = measure(&profile, &stage, self.version, &live)?;
        require(evidence.verified_controls() && live())?;
        let program = stage.install_worker(&sid, self.worker, self.worker_sha256, &live)?;
        require(live())?;
        let (ends, streams) = ChildEnds::pair()?;
        let process = Process::text(&profile, &stage.root, &program, &ends)?;
        drop(ends);
        require(live())?;
        Ok(Suspended {
            streams,
            inner: Session {
                process,
                stage,
                profile,
                cleaned: false,
                attempted_snapshot: false,
                revocation: None,
            },
        })
    }
}

impl Suspended {
    /// Call under the live supervisor's admission guard.
    pub fn start(mut self) -> io::Result<(Session, Streams)> {
        self.inner
            .process
            .verify(&self.inner.profile)
            .map_err(rejected)?;
        self.inner.process.resume().map_err(rejected)?;
        Ok((self.inner, self.streams))
    }
}

impl Session {
    pub fn pid(&self) -> u32 {
        self.process.pid
    }

    pub fn root(&self) -> &Path {
        &self.stage.root
    }

    pub fn running(&self) -> bool {
        !self.cleaned && self.process.verify(&self.profile).is_ok()
    }

    pub fn snapshot_revocation(&mut self) -> io::Result<Weak<Revocation>> {
        if self.revocation.is_some() || self.attempted_snapshot || !self.running() {
            return Err(rejected(()));
        }
        let stop = Arc::new(Revocation(
            self.process.termination_handle().map_err(rejected)?,
        ));
        let weak = Arc::downgrade(&stop);
        self.revocation = Some(stop);
        Ok(weak)
    }

    /// The host may authorize a single read-only, temporary snapshot after
    /// verifying this program's protocol and the original user's decision.
    /// Untrusted input can choose neither a filename nor an ACL.
    pub fn publish_snapshot(
        &mut self,
        bytes: &[u8],
        approve: impl FnOnce(&mut dyn FnMut() -> bool) -> bool,
    ) -> io::Result<()> {
        if self.revocation.is_none() || self.attempted_snapshot || !self.running() {
            return Err(rejected(()));
        }
        self.attempted_snapshot = true;
        let process = &self.process;
        let profile = &self.profile;
        let sid = profile.text().map_err(rejected)?;
        self.stage
            .publish_snapshot(&sid, bytes, |grant| {
                approve(&mut || process.verify(profile).is_ok() && grant())
            })
            .map_err(rejected)
    }

    pub fn terminate(&mut self) {
        self.process.terminate();
    }

    /// A process exit alone is insufficient. Return a code only after
    /// observing an empty job and removing all files and the LPAC profile.
    pub fn try_wait(&mut self) -> io::Result<Option<i32>> {
        let Some(code) = self.process.poll(0).map_err(rejected)? else {
            return Ok(None);
        };
        if !self.cleaned {
            let files = self.stage.remove();
            let container = self.profile.remove();
            if !files || !container {
                return Err(rejected(()));
            }
            self.revocation = None;
            self.cleaned = true;
        }
        Ok(Some(code as i32))
    }
}
