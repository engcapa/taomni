//! Credential-free v2 text for the original approved Linux peer. Use
//! the distribution runtime, two sealed binaries and an empty home. The
//! dispatch token and the selected local project never enter this namespace.
use super::{AcpLaunchPlan, OrchestrationError, Pin, Process, Transport};
use crate::orchestration::{
    acp_actor::{AcpActor, text_binding::Binding},
    actor_process::ActorProcess,
    cli_install::resolve_managed_cli_binary,
    controlled_exec::check_linux_isolation,
    launch_admission,
    lease_renewal::source::read_private,
    linux_sandbox,
    policy::CapabilityLevel,
    provider_guard::PreparedCommand,
    provider_private::unavailable,
    scheduler::ClaimedDispatch,
    service::OrchestrationService,
};
use std::{io, os::fd::AsRawFd, path::Path, process::Stdio, sync::atomic::Ordering};
use tokio::process::Command;

#[path = "acp_linux_executable.rs"]
mod executable;
#[path = "acp_linux_workspace.rs"]
mod workspace;
use executable::{Copy, Identity, capture};

type Result<T> = std::result::Result<T, OrchestrationError>;
const CLI: &str = "/run/taomni/cli";
const WORKER: &str = "/run/taomni/provider";

struct Pair {
    cli: Copy,
    worker: Copy,
}

struct Original {
    cli: Identity,
    worker: Identity,
}

impl Original {
    fn current(&self, binding: &Binding) -> bool {
        binding.pin.linux_text()
            && Pin::configured().is_ok_and(|pin| pin == binding.pin)
            && std::env::var_os("TAOMNI_ORCH_ACP_BIN").as_deref()
                == Some(binding.program.as_os_str())
            && self.worker.current(&binding.program)
            && self.cli.current(&binding.cli)
    }
}

pub(in crate::orchestration::acp_actor) struct Text {
    pub session: ActorProcess,
    pub(in crate::orchestration::acp_actor) binding: Binding,
    original: Original,
    published: Option<std::sync::Arc<crate::orchestration::acp_document::SnapshotRevocation>>,
}

impl Pair {
    fn command(&self, digest: &str) -> Command {
        let cli = self.cli.file.as_raw_fd();
        let worker = self.worker.file.as_raw_fd();
        let mut cmd = Command::new(linux_sandbox::BWRAP);
        cmd.env_clear()
            .current_dir("/")
            .process_group(0)
            .kill_on_drop(true)
            .args(linux_sandbox::inference_args())
            .args(["--dir", "/home/worker", "--dir", "/run/taomni"]);
        for (fd, target) in [(cli, CLI), (worker, WORKER)] {
            cmd.args(["--perms", "0500", "--ro-bind-data"])
                .arg(fd.to_string())
                .arg(target);
        }
        cmd.args([
            "--remount-ro",
            "/",
            "--remount-ro",
            "/dev",
            "--clearenv",
            "--setenv",
            "HOME",
            "/home/worker",
            "--setenv",
            "LANG",
            "C",
            "--setenv",
            "TZ",
            "UTC",
            "--chdir",
            "/",
            "--",
            CLI,
            "--taomni-verified-worker-v1",
            "acp-v2",
            digest,
            "--acp",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
        // SAFETY: the pair stays alive until spawn returns. Only the child
        // changes the close-on-exec flags and its own resource limits.
        unsafe {
            cmd.pre_exec(move || {
                if libc::fcntl(cli, libc::F_SETFD, 0) != 0
                    || libc::fcntl(worker, libc::F_SETFD, 0) != 0
                {
                    return Err(io::Error::last_os_error());
                }
                for (kind, cap) in [
                    (libc::RLIMIT_CORE, 0),
                    (libc::RLIMIT_CPU, 120),
                    (libc::RLIMIT_FSIZE, 256 * 1024 * 1024),
                    (libc::RLIMIT_AS, 2 * 1024 * 1024 * 1024),
                    (libc::RLIMIT_NPROC, 128),
                ] {
                    let limit = libc::rlimit {
                        rlim_cur: cap,
                        rlim_max: cap,
                    };
                    if libc::setrlimit(kind, &limit) != 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                Ok(())
            });
        }
        cmd
    }
}

pub(super) async fn open(plan: &AcpLaunchPlan, pin: &Pin) -> Result<Transport> {
    if !pin.linux_text() || plan.attempt_epoch != 1 || plan.context_generation != 1 {
        return Err(unavailable());
    }
    let (weak, vault) = launch_admission::model_owner()?;
    let owner = weak.upgrade().ok_or_else(unavailable)?;
    let exe = std::env::current_exe().map_err(|_| unavailable())?;
    let cli = resolve_managed_cli_binary(&exe)?.path;
    let path = std::env::var("TAOMNI_ORCH_ACP_BIN").map_err(|_| unavailable())?;
    let binding = Binding::new(plan, pin, &cli, Path::new(&path), vault)?;
    let verify = || {
        binding.verify(&owner, plan.attempt_epoch, None, read_private)?;
        binding.verify_document(&owner)
    };
    verify()?;
    let candidate = binding.clone();
    let pair = tokio::task::spawn_blocking(move || {
        let live = || weak.upgrade().is_some_and(|owner| candidate.live(&owner));
        let proof = check_linux_isolation(&live);
        if proof.filesystem_sandbox != CapabilityLevel::Supported
            || proof.network_isolation != CapabilityLevel::Supported
            || !live()
        {
            return Err(unavailable());
        }
        Ok(Pair {
            cli: capture(&candidate.cli, &candidate.pin.cli_sha256, &live)?,
            worker: capture(&candidate.program, &candidate.pin.worker_sha256, &live)?,
        })
    })
    .await
    .map_err(|_| unavailable())??;
    let mut command = PreparedCommand::isolated_process(pair.command(&pin.worker_sha256));
    let original = Original {
        cli: pair.cli.source,
        worker: pair.worker.source,
    };
    verify()?;
    if !original.current(&binding) {
        return Err(unavailable());
    }
    let mut session =
        ActorProcess::spawn(&mut command, &plan.extra_env).map_err(|_| unavailable())?;
    drop(pair.cli.file);
    drop(pair.worker.file);
    let (Some(stdin), Some(stdout)) = (session.stdin.take(), session.stdout.take()) else {
        session.terminate_now();
        return Err(unavailable());
    };
    if verify().is_err() || !original.current(&binding) || session.id().is_none() {
        session.terminate_now();
        return Err(unavailable());
    }
    Ok(Transport {
        owner: Process::Text(Text {
            session,
            binding,
            original,
            published: None,
        }),
        stdin,
        stdout,
        stderr: None,
    })
}

impl AcpActor {
    pub(in crate::orchestration) fn verify_text(
        &self,
        owner: &OrchestrationService,
        claim: &ClaimedDispatch,
        lease: &Path,
        rotated: Option<&str>,
        binary: &str,
    ) -> Result<()> {
        let mut child = self.child.try_lock().map_err(|_| unavailable())?;
        let Process::Text(text) = &mut *child else {
            return Err(unavailable());
        };
        let binding = &text.binding;
        if self.stopped.load(Ordering::Acquire)
            || !binding.live(owner)
            || !text.original.current(binding)
            || binding.program != Path::new(binary)
            || binding.lease != lease
            || !binding.matches(claim)
            || text
                .session
                .try_wait()
                .map_err(|_| unavailable())?
                .is_some()
            || text.session.id().is_none()
        {
            return Err(unavailable());
        }
        if let Some(token) = rotated {
            binding.verify(owner, claim.epoch as u64, Some(token), read_private)?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "acp_linux_tests.rs"]
mod tests;
