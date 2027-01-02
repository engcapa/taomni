//! Ownership of the actual provider process, not its stdout/EOF status.
use super::actor_io::{DEFAULT_STOP_GRACE_MS, ProcessExitProof, terminate_process_group};
use super::adapters::LivenessState;
use std::io;
use std::ops::{Deref, DerefMut};
use std::time::Duration;
use tokio::process::Child;

pub(super) struct ActorProcess {
    child: Child,
    pid: Option<u32>,
    proof: Option<ProcessExitProof>,
    #[cfg(target_os = "linux")]
    managed_namespace: bool,
    #[cfg(target_os = "linux")]
    broker: Option<super::model_gateway::Guard>,
    #[cfg(target_os = "linux")]
    acp_sources: Option<super::acp_peer::Sources>,
    #[cfg(any(windows, target_os = "macos"))]
    containment: crate::plugin::host::ActorProcessContainment,
}

impl ActorProcess {
    pub(super) fn spawn(
        command: &mut super::provider_guard::PreparedCommand,
        extra_env: &[(String, String)],
    ) -> io::Result<Self> {
        // Reuse the native ownership mechanism already used by Core plugin
        // hosts. Windows creates its Job before allowing the child to run;
        // macOS creates an independent group with a parent-death watchdog.
        #[cfg(any(windows, target_os = "macos"))]
        let mut containment =
            crate::plugin::host::ActorProcessContainment::prepare(command.as_std_mut())?;
        let child = super::launch_admission::spawn(|| command.spawn())?;
        let pid = child.id();
        #[cfg(windows)]
        containment.attach_handle(
            child
                .raw_handle()
                .ok_or_else(|| io::Error::other("missing suspended provider handle"))?,
        )?;
        #[cfg(target_os = "macos")]
        containment
            .attach_pid(pid.ok_or_else(|| io::Error::other("missing provider process id"))?)?;
        #[cfg(not(target_os = "linux"))]
        let _ = extra_env;
        Ok(Self {
            child,
            pid,
            proof: None,
            #[cfg(target_os = "linux")]
            broker: command.broker.take(),
            #[cfg(target_os = "linux")]
            acp_sources: command.acp_sources.take(),
            #[cfg(target_os = "linux")]
            managed_namespace: extra_env
                .iter()
                .any(|(key, value)| key == "TAOMNI_MANAGED_PROVIDER" && value == "1"),
            #[cfg(any(windows, target_os = "macos"))]
            containment,
        })
    }

    #[cfg(target_os = "linux")]
    pub(super) fn acp_matches(&self, pin: &super::acp_peer::Pin) -> bool {
        self.acp_sources
            .as_ref()
            .is_some_and(|sources| sources.matches(pin))
    }

    #[cfg(target_os = "linux")]
    pub(super) fn acp_matches_paths(
        &self,
        pin: &super::acp_peer::Pin,
        program: &std::path::Path,
        cli: &std::path::Path,
    ) -> bool {
        self.acp_sources
            .as_ref()
            .is_some_and(|sources| sources.matches_paths(pin, program, cli))
    }

    pub(super) async fn stop(&mut self) -> ProcessExitProof {
        #[cfg(target_os = "linux")]
        drop(self.broker.take());
        if let Some(proof) = &self.proof {
            return proof.clone();
        }
        let grace = Duration::from_millis(DEFAULT_STOP_GRACE_MS);
        let graceful = tokio::time::timeout(grace, self.child.wait())
            .await
            .ok()
            .and_then(Result::ok);
        // A parent exiting gracefully is not enough for a process group/job.
        // Terminate the owned collection even when the leader already exited.
        #[cfg(any(windows, target_os = "macos"))]
        self.containment.terminate();
        if graceful.is_none() {
            self.terminate_now();
        }
        let exit = match graceful {
            Some(status) => Some(status),
            None => tokio::time::timeout(Duration::from_secs(2), self.child.wait())
                .await
                .ok()
                .and_then(Result::ok),
        };
        #[cfg(any(windows, target_os = "macos"))]
        let empty = {
            let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
            loop {
                match self.containment.is_empty() {
                    Ok(true) => break true,
                    Ok(false) if tokio::time::Instant::now() < deadline => {
                        tokio::time::sleep(Duration::from_millis(20)).await
                    }
                    _ => break false,
                }
            }
        };
        #[cfg(target_os = "linux")]
        let empty = if self.managed_namespace {
            // A normal bubblewrap exit observes the PID namespace's reaper.
            // If the outer owner was killed by a signal, parent-death cleanup
            // was requested but we have no positive namespace-exit receipt.
            // Retain a fenced worktree instead of claiming it is reusable.
            exit.as_ref().is_some_and(|status| status.code().is_some())
        } else {
            self.pid.is_some_and(process_group_gone)
        };
        let confirmed_exited = exit.is_some() && empty;
        let proof = ProcessExitProof {
            pid: self.pid,
            exit_code: exit.and_then(|status| status.code()),
            confirmed_exited,
            liveness: if confirmed_exited {
                LivenessState::ExitedReclaimed
            } else {
                LivenessState::Unverifiable
            },
        };
        self.proof = Some(proof.clone());
        proof
    }

    pub(super) fn terminate_now(&mut self) {
        #[cfg(any(windows, target_os = "macos"))]
        self.containment.terminate();
        #[cfg(target_os = "linux")]
        terminate_process_group(self.child.id());
        // Tokio's owned child also has kill_on_drop as defense in depth.
        if self.child.id().is_some() {
            let _ = self.child.start_kill();
        }
    }
}

#[cfg(target_os = "linux")]
fn process_group_gone(pid: u32) -> bool {
    // Signal 0 never kills anyone. A missing group is positive evidence; a
    // reused PID, live descendant, permission failure or zombie is not.
    (unsafe { libc::kill(-(pid as libc::pid_t), 0) }) == -1
        && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
}

impl Deref for ActorProcess {
    type Target = Child;
    fn deref(&self) -> &Child {
        &self.child
    }
}

impl DerefMut for ActorProcess {
    fn deref_mut(&mut self) -> &mut Child {
        &mut self.child
    }
}

impl Drop for ActorProcess {
    fn drop(&mut self) {
        if !self
            .proof
            .as_ref()
            .is_some_and(|proof| proof.confirmed_exited)
        {
            self.terminate_now();
        }
    }
}
