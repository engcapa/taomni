//! Restricted, credential-free ACP v2 over stdio. The executable is the
//! only configurable input. No shell, model arguments, worktree, user
//! environment, shared home or inherited authorization handle is exposed.
pub use super::pipes::Streams;
use super::{
    Result, job::Process, measure, pipes::ChildEnds, require, stage::Stage, token::Profile,
};
use std::{io, path::Path};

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
            self.cleaned = true;
        }
        Ok(Some(code as i32))
    }
}
