//! Only the approved bytes cross the launcher boundary. The two host
//! identities remain private to the supervisor until the final launch check.
use super::{OrchestrationService, Result, denied, pty_catalog::Preset};
use crate::orchestration::linux_sandbox::{
    self,
    executable::{Copy, Identity, capture_pty},
};
use std::{
    path::Path,
    sync::Weak,
    time::{Duration, Instant},
};
use tokio::process::Command;
use tokio_util::sync::CancellationToken;

pub(super) const CHECK: &str = "/run/taomni/check";
const WORKER: &str = "/run/taomni/provider";

pub(super) struct Programs {
    check: Copy,
    worker: Copy,
    binding: String,
}

pub(super) struct Sources {
    check: Identity,
    worker: Identity,
    binding: String,
}

impl Sources {
    pub(super) fn current(&self, cli: &Path, preset: &Preset) -> bool {
        self.binding == preset.binding()
            && self.check.current(cli)
            && self.worker.current(&preset.executable)
    }
}

// Files are private inputs to the launch, never programs chosen from the
// worktree or from user data. Validate before reading and after the await.
pub(super) fn eligible(cli: &Path, preset: &Preset, root: &Path, profile: &Path) -> bool {
    let program = &preset.executable;
    cli != program
        && root.canonicalize().is_ok_and(|actual| actual == root)
        && linux_sandbox::is_safe_worktree(root)
        && root.is_dir()
        && !profile.starts_with(root)
        && (!root.starts_with(profile) || root.starts_with(profile.join("worktrees")))
        && [cli, program]
            .iter()
            .all(|p| !p.starts_with(root) && !p.starts_with(profile))
        && std::env::var("TAOMNI_ORCH_PROVIDER_NETWORK").as_deref() != Ok("allow")
}

impl Programs {
    pub(super) async fn prepare(
        cli: &Path,
        preset: &Preset,
        service: Weak<OrchestrationService>,
        epoch: u64,
    ) -> Result<Self> {
        let stop = CancellationToken::new();
        let _cancel = stop.drop_guard_ref();
        let token = stop.clone();
        let cli = cli.to_owned();
        let preset = preset.clone();
        let started = Instant::now();
        tokio::task::spawn_blocking(move || {
            let live = || {
                !token.is_cancelled()
                    && started.elapsed() < Duration::from_secs(60)
                    && service.upgrade().is_some_and(|owner| {
                        owner.is_primary_writer()
                            && !owner.is_read_only()
                            && owner.vault_epoch() == epoch
                            && !owner.is_vault_locked()
                    })
            };
            Self::capture(&cli, &preset, &live)
        })
        .await
        .map_err(|_| denied())?
    }

    fn capture(cli: &Path, preset: &Preset, live: &dyn Fn() -> bool) -> Result<Self> {
        if cli == preset.executable {
            return Err(denied());
        }
        let worker =
            capture_pty(&preset.executable, &preset.worker_sha256, live).map_err(|_| denied())?;
        let check = capture_pty(cli, &preset.cli_sha256, live).map_err(|_| denied())?;
        if !live() || !worker.current(&preset.executable) || !check.current(cli) {
            return Err(denied());
        }
        Ok(Self {
            worker,
            check,
            binding: preset.binding(),
        })
    }

    pub(super) fn mount(self, command: &mut Command) -> Sources {
        Sources {
            check: self.check.mount(command, CHECK),
            worker: self.worker.mount(command, WORKER),
            binding: self.binding,
        }
    }
}

#[cfg(test)]
#[path = "image_tests.rs"]
mod tests;
