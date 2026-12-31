//! Only the sealed native image is executable in this guest. No CLI wrapper,
//! persistent home, worktree, model gateway, caller environment or PATH.
use super::{
    Owner, READ_LIMIT, denied,
    program::Program,
    wire::{self, Observation, Stage},
};
use crate::orchestration::{
    actor_io::ProcessExitProof,
    actor_process::ActorProcess,
    adapters::LivenessState,
    controlled_exec::check_linux_isolation,
    linux_sandbox::{self, executable},
    policy::CapabilityLevel,
    provider_guard::PreparedCommand,
};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    io,
    process::Stdio,
    time::{Duration, Instant},
};
use tokio::{io::BufReader, process::Command};
use tokio_util::sync::CancellationToken;

const IMAGE: &str = "/run/taomni/cline";
const EXCHANGE_LIMIT: Duration = Duration::from_secs(20);

#[derive(PartialEq, Eq, Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Exit {
    NotStarted,
    Clean,
    Failed,
    Unconfirmed,
}

pub(super) struct Outcome {
    pub exit: Exit,
    pub observation: Observation,
}

impl Outcome {
    pub(super) fn before_spawn(stage: Stage) -> Self {
        Self {
            exit: Exit::NotStarted,
            observation: Observation::failure(stage),
        }
    }

    fn lost() -> Self {
        Self {
            exit: Exit::Unconfirmed,
            observation: Observation::failure(Stage::ExitUnconfirmed),
        }
    }

    fn stopped(pid: Option<u32>, proof: ProcessExitProof, observation: Observation) -> Self {
        if pid.is_none()
            || pid != proof.pid
            || !proof.confirmed_exited
            || proof.liveness != LivenessState::ExitedReclaimed
            || proof.exit_code.is_none()
        {
            return Self::lost();
        }
        let exit = if proof.exit_code == Some(0) {
            Exit::Clean
        } else {
            Exit::Failed
        };
        Self { exit, observation }
    }

    pub(super) fn receipt(self, cancelled: bool) -> Value {
        // Never report an advertised capability after a failed or uncertain
        // exit. The cancellation acknowledgement is not the exit receipt.
        let result = match self.exit {
            Exit::Unconfirmed => Observation::failure(Stage::ExitUnconfirmed),
            _ if cancelled => Observation::failure(Stage::Cancelled),
            Exit::Failed if self.observation.load.is_some() => {
                Observation::failure(Stage::ExitFailed)
            }
            _ => self.observation,
        };
        json!({"exit":self.exit,"stage":result.stage,"loadSession":result.load,"planMode":result.mode})
    }
}

fn base() -> Command {
    let mut cmd = Command::new(linux_sandbox::BWRAP);
    cmd.env_clear()
        .current_dir("/")
        .process_group(0)
        .kill_on_drop(true)
        .args(linux_sandbox::inference_args())
        .args([
            "--dir",
            "/workspace",
            "--dir",
            "/run/taomni",
            "--dir",
            "/tmp/home",
            "--dir",
            "/tmp/config",
            "--dir",
            "/tmp/data",
        ]);
    cmd
}

fn finish(cmd: &mut Command) {
    cmd.args([
        "--remount-ro",
        "/",
        "--remount-ro",
        "/dev",
        "--clearenv",
        "--setenv",
        "HOME",
        "/tmp/home",
        "--setenv",
        "LANG",
        "C",
        "--setenv",
        "TZ",
        "UTC",
        "--chdir",
        "/workspace",
        "--",
        IMAGE,
        "--acp",
        "--config",
        "/tmp/config",
        "--data-dir",
        "/tmp/data",
        "--cwd",
        "/workspace",
        "--auto-approve",
        "false",
    ])
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    // SAFETY: no allocation or shared state. Set limits in the child before
    // bwrap. This runtime embeds Bun, whose JS heap reserves virtual space.
    unsafe {
        cmd.pre_exec(|| {
            for (kind, cap) in [
                (libc::RLIMIT_CORE, 0),
                (libc::RLIMIT_CPU, 20),
                (libc::RLIMIT_FSIZE, 8 * 1024 * 1024),
                (libc::RLIMIT_AS, 128_u64 * 1024 * 1024 * 1024),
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
}

async fn open(
    owner: &Owner<'_>,
    program: &Program,
    check_plan: bool,
    stop: &CancellationToken,
    copy: executable::Copy,
) -> Outcome {
    let mut cmd = base();
    let original = copy.mount(&mut cmd, IMAGE);
    finish(&mut cmd);
    let mut launch = PreparedCommand::isolated_process(cmd);
    let original_live = || program.current(owner) && original.current(program.pin.path());
    if !original_live() {
        return Outcome::before_spawn(Stage::ProgramChanged);
    }
    // Serialize only the hand-off to the OS with revocation, never a wait.
    // The marker is local ActorProcess ownership metadata, not child env.
    let child = owner.with(|| {
        if stop.is_cancelled() {
            return Err(denied());
        }
        ActorProcess::spawn(
            &mut launch,
            &[("TAOMNI_MANAGED_PROVIDER".into(), "1".into())],
        )
        .map_err(|_| denied())
    });
    drop(launch);
    let Ok(mut child) = child else {
        return Outcome::before_spawn(Stage::LaunchFailed);
    };
    let pid = child.id();
    let valid = || !stop.is_cancelled() && owner.current() && original_live();
    let invalidated = async {
        loop {
            if !valid() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    };
    let mut observed = match (pid, child.stdin.take(), child.stdout.take()) {
        (Some(_), Some(input), Some(output)) => {
            let response = tokio::select! {
                biased;
                _=stop.cancelled()=>Err(Stage::Cancelled),
                _=invalidated=>Err(Stage::ProgramChanged),
                _=tokio::time::sleep(EXCHANGE_LIMIT)=>Err(Stage::TimedOut),
                result=wire::exchange(&program.pin,check_plan,input,BufReader::new(output),&valid)=>result,
            };
            response.unwrap_or_else(Observation::failure)
        }
        _ => Observation::failure(Stage::LaunchFailed),
    };
    let proof = child.stop().await;
    if !original_live() {
        observed = Observation::failure(Stage::ProgramChanged);
    }
    Outcome::stopped(pid, proof, observed)
}

pub(super) fn run(
    owner: &Owner<'_>,
    program: &Program,
    check_plan: bool,
    stop: &CancellationToken,
) -> Outcome {
    let started = Instant::now();
    let live = || !stop.is_cancelled() && started.elapsed() < READ_LIMIT && owner.current();
    if !live() || !program.current(owner) {
        return Outcome::before_spawn(Stage::ProgramChanged);
    }
    let isolation = check_linux_isolation(&live);
    if !live()
        || isolation.filesystem_sandbox != CapabilityLevel::Supported
        || isolation.network_isolation != CapabilityLevel::Supported
    {
        return Outcome::before_spawn(Stage::IsolationFailed);
    }
    let Ok(copy) = executable::capture(program.pin.path(), &program.pin.sha256, &live) else {
        return Outcome::before_spawn(Stage::ProgramChanged);
    };
    if !live() || !program.current(owner) || !copy.current(program.pin.path()) {
        return Outcome::before_spawn(Stage::ProgramChanged);
    }
    // execute_at_epoch is a synchronous wire admission shared by multiple
    // transports, including runtime worker threads. Never nest a runtime.
    std::thread::scope(|scope| {
        let thread = std::thread::Builder::new()
            .name("cline-readiness".into())
            .spawn_scoped(scope, move || {
                let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return Outcome::before_spawn(Stage::LaunchFailed);
                };
                runtime.block_on(open(owner, program, check_plan, stop, copy))
            });
        match thread {
            Ok(worker) => worker.join().unwrap_or_else(|_| Outcome::lost()),
            Err(_) => Outcome::before_spawn(Stage::LaunchFailed),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::cline_probe::linux::wire::Mode;

    #[test]
    fn r1196_cline_command_has_only_fixed_acp_arguments_and_no_host_paths_or_authorities() {
        let mut cmd = base();
        finish(&mut cmd);
        let std = cmd.as_std();
        let args: Vec<_> = std.get_args().map(|s| s.to_str().unwrap()).collect();
        let i = args.iter().position(|s| *s == "--").unwrap();
        assert_eq!(
            &args[i + 1..],
            &[
                IMAGE,
                "--acp",
                "--config",
                "/tmp/config",
                "--data-dir",
                "/tmp/data",
                "--cwd",
                "/workspace",
                "--auto-approve",
                "false"
            ]
        );
        for required in [
            "--unshare-all",
            "--unshare-pid",
            "--cap-drop",
            "--disable-userns",
            "--new-session",
            "--clearenv",
            "--die-with-parent",
            "--tmpfs",
        ] {
            assert!(args.contains(&required), "{required}");
        }
        for forbidden in [
            "/home",
            "/bin",
            "/usr/bin",
            "/etc/ssl",
            "/etc/hosts",
            "/etc/resolv.conf",
            "--share-net",
            "--bind",
            "--provider",
            "--key",
            "--hooks-dir",
            "--yolo",
            "PATH",
        ] {
            assert!(!args.contains(&forbidden), "{forbidden}");
        }
        assert_eq!(std.get_envs().count(), 0);
    }

    fn opened() -> Observation {
        Observation {
            stage: Stage::Opened,
            load: Some(true),
            mode: Some(Mode::Confirmed),
        }
    }

    #[test]
    fn r1196_cline_exact_namespace_exit_is_required_even_after_valid_responses() {
        let good = ProcessExitProof {
            pid: Some(45),
            exit_code: Some(0),
            confirmed_exited: true,
            liveness: LivenessState::ExitedReclaimed,
        };
        for bad in [
            ProcessExitProof {
                pid: Some(77),
                ..good.clone()
            },
            ProcessExitProof {
                confirmed_exited: false,
                ..good.clone()
            },
            ProcessExitProof {
                liveness: LivenessState::Unverifiable,
                ..good.clone()
            },
            ProcessExitProof {
                exit_code: None,
                ..good.clone()
            },
        ] {
            let result = Outcome::stopped(Some(45), bad, opened());
            assert_eq!(result.exit, Exit::Unconfirmed);
            assert_eq!(
                result.receipt(false),
                json!({"exit":"unconfirmed","stage":"exitUnconfirmed",
                "loadSession":null,"planMode":null})
            );
        }
        let failed = ProcessExitProof {
            exit_code: Some(1),
            ..good.clone()
        };
        assert_eq!(
            Outcome::stopped(Some(45), failed, opened()).receipt(false)["stage"],
            "exitFailed"
        );
        assert_eq!(
            Outcome::stopped(Some(45), good.clone(), opened()).receipt(true)["stage"],
            "cancelled"
        );
        assert_eq!(
            Outcome::stopped(Some(45), good, opened()).receipt(false)["planMode"],
            "confirmed"
        );
    }
}
