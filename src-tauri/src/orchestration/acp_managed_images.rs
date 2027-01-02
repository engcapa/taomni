//! Managed ACP v2 starts the same two approved images, not mutable names.
//! Unlike offline text the CLI's original guest path is also the tool route;
//! overlay that path with sealed data rather than changing the tool surface.
use super::{OrchestrationError, Pin, requested, unavailable};
use crate::orchestration::linux_sandbox::executable::{Copy, Identity, capture_pty};
use std::path::{Path, PathBuf};

const WORKER: &str = "/run/taomni/provider";

pub(in crate::orchestration) struct Mount<'a> {
    pin: Pin,
    program: &'a Path,
    cli: &'a Path,
    images: Option<Images>,
}

struct Images {
    worker: Copy,
    checker: Copy,
}

// Preserve the initial host identities for the actual spawn and for
// following turns on this resident actor. A same-byte replacement is not
// the original source, although the sealed images cannot be substituted.
pub(in crate::orchestration) struct Sources {
    pin: Pin,
    program: PathBuf,
    cli: PathBuf,
    worker: Identity,
    checker: Identity,
}

type Result<T> = std::result::Result<T, OrchestrationError>;

impl<'a> Mount<'a> {
    pub(in crate::orchestration) fn resolve(
        agent: Option<&str>,
        provider: &str,
        program: &'a Path,
        cli: Option<&'a Path>,
        root: &Path,
        profile: &Path,
        resident: bool,
    ) -> Result<Option<Self>> {
        if !requested(agent.unwrap_or_default()) {
            return Ok(None);
        }
        let pin = Pin::configured()?;
        let cli = cli.ok_or_else(unavailable)?;
        let configured = std::env::var("TAOMNI_ORCH_ACP_BIN").map_err(|_| unavailable())?;
        let mount = Path::new("/run/taomni");
        if pin.text_only()
            || provider != "acp"
            || program != Path::new(&configured)
            || [root, profile, program, cli]
                .iter()
                .any(|p| p.starts_with(mount) || mount.starts_with(p))
        {
            return Err(unavailable());
        }
        // Standalone test clients have no supervisor epoch. A production
        // launch does; recheck it during both bounded image reads.
        let owner = crate::orchestration::launch_admission::model_owner().ok();
        if owner.is_none() && !resident && !cfg!(test) {
            return Err(unavailable());
        }
        let live = || {
            owner.as_ref().is_none_or(|(weak, epoch)| {
                weak.upgrade().is_some_and(|owner| {
                    owner.vault_epoch() == *epoch
                        && !owner.is_vault_locked()
                        && owner.is_primary_writer()
                        && !owner.is_read_only()
                        && !owner.is_frozen()
                })
            })
        };
        if resident {
            // Resident verification cannot spawn. Its owned ActorProcess
            // separately checks the original source identities. Reuse the
            // existing byte verification, not a new sealed copy each renewal.
            if !live()
                || crate::orchestration::model_gateway::fingerprint(program)? != pin.worker_sha256
                || crate::orchestration::model_gateway::fingerprint(cli)? != pin.cli_sha256
                || !live()
            {
                return Err(unavailable());
            }
            return Ok(Some(Self {
                pin,
                program,
                cli,
                images: None,
            }));
        }
        Self::capture(pin, program, cli, &live).map(Some)
    }

    pub(super) fn capture(
        pin: Pin,
        program: &'a Path,
        cli: &'a Path,
        live: &dyn Fn() -> bool,
    ) -> Result<Self> {
        if pin.text_only() || cli == program {
            return Err(unavailable());
        }
        // Use the existing common sealing implementation at the old
        // managed executable fingerprint ceiling of 1 GiB per image.
        let worker = capture_pty(program, &pin.worker_sha256, live)?;
        let checker = capture_pty(cli, &pin.cli_sha256, live)?;
        if !live() || !worker.current(program) || !checker.current(cli) {
            return Err(unavailable());
        }
        Ok(Self {
            pin,
            program,
            cli,
            images: Some(Images { worker, checker }),
        })
    }

    pub(in crate::orchestration) fn pin(&self) -> &Pin {
        &self.pin
    }

    pub(in crate::orchestration) fn attach(
        self,
        cmd: &mut tokio::process::Command,
    ) -> Result<Sources> {
        let images = self.images.ok_or_else(unavailable)?;
        if !images.worker.current(self.program) || !images.checker.current(self.cli) {
            return Err(unavailable());
        }
        let sources = Sources {
            checker: images.checker.mount(cmd, self.cli),
            worker: images.worker.mount(cmd, WORKER),
            cli: self.cli.to_owned(),
            program: self.program.to_owned(),
            pin: self.pin,
        };
        cmd.arg("--")
            .arg(&sources.cli)
            .arg("--taomni-verified-worker-v1")
            .arg("acp-v2")
            .arg(&sources.pin.worker_sha256);
        Ok(sources)
    }
}

impl Sources {
    fn current_for(&self, pin: &Pin, program: &Path, cli: &Path) -> bool {
        &self.pin == pin
            && self.program == program
            && self.cli == cli
            && self.worker.current(&self.program)
            && self.checker.current(&self.cli)
    }

    pub(in crate::orchestration) fn current(&self) -> bool {
        Pin::configured().is_ok_and(|pin| {
            std::env::var_os("TAOMNI_ORCH_ACP_BIN")
                .is_some_and(|program| self.current_for(&pin, Path::new(&program), &self.cli))
        })
    }

    pub(in crate::orchestration) fn matches(&self, pin: &Pin) -> bool {
        &self.pin == pin && self.current()
    }

    pub(in crate::orchestration) fn matches_paths(
        &self,
        pin: &Pin,
        program: &Path,
        cli: &Path,
    ) -> bool {
        self.current_for(pin, program, cli) && self.current()
    }
}

#[path = "acp_managed_spawn.rs"]
mod spawn;
pub(in crate::orchestration) use spawn::Permit;

#[cfg(test)]
#[path = "acp_managed_image_tests.rs"]
mod tests;
