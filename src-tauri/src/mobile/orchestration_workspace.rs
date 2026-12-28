//! Live authorization and bounded process ownership for mobile workspace writes.
use super::{
    auth::Auth,
    orchestration_git::resolve_authorized_workspace_target,
    server::{ApiError, Service},
};
use crate::plugin::host::ManagedProcessContainment;
use std::{
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use taomni_plugin_services::{CoreOperationPermit, OperationKind};
use taomni_profile_locks::VaultOperationLease;

const TERMINATION_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_GIT_OUTPUT: u64 = 8 * 1024 * 1024;

/// Empty (never initialized) Vault retains nonsecret local workspaces. For an
/// initialized Vault retain real service admission through termination and
/// publication; revocation closes it before password transitions drain work.
pub(super) struct VaultFence {
    epoch: u64,
    permit: Option<CoreOperationPermit>,
    _empty_lease: Option<VaultOperationLease>,
}

impl VaultFence {
    pub(super) fn begin(s: &Service, epoch: u64, deadline: Instant) -> Result<Self, ApiError> {
        let state = s.core.state();
        let service = state.core.orchestration.service();
        if s.cancel.is_cancelled()
            || service.is_frozen()
            || service.is_vault_locked()
            || service.vault_epoch() != epoch
        {
            return Err("workspace_authority_changed".into());
        }
        let permit = if state
            .core
            .vault
            .is_initialized()
            .map_err(|_| "workspace_authority_changed")?
        {
            Some(
                state
                    .plugins
                    .admit_core_operation(OperationKind::WriteData, deadline)
                    .map_err(|_| "workspace_authority_changed")?,
            )
        } else {
            None
        };
        let empty_lease = if permit.is_none() {
            Some(
                state
                    .plugins
                    .hold_empty_vault_workspace()
                    .map_err(|_| "workspace_authority_changed")?,
            )
        } else {
            None
        };
        let fence = Self {
            epoch,
            permit,
            _empty_lease: empty_lease,
        };
        fence.check(s)?;
        Ok(fence)
    }

    pub(super) fn with_current<T>(
        &self,
        s: &Service,
        action: impl FnOnce() -> Result<T, ApiError>,
    ) -> Result<T, ApiError> {
        self.check(s)?;
        match &self.permit {
            Some(permit) => permit
                .with_current(action)
                .map_err(|_| ApiError::from("workspace_authority_changed"))?,
            // The empty-Vault shared profile lease excludes initialization.
            None => action(),
        }
    }

    pub(super) fn check(&self, s: &Service) -> Result<(), ApiError> {
        let state = s.core.state();
        let core = state.core.orchestration.service();
        if s.cancel.is_cancelled()
            || core.is_frozen()
            || core.is_vault_locked()
            || core.vault_epoch() != self.epoch
        {
            return Err("workspace_authority_changed".into());
        }
        let live = match &self.permit {
            Some(permit) => {
                permit.check_current().is_ok()
                    && state.core.vault.cached_root_is_current().unwrap_or(false)
            }
            None => state
                .core
                .vault
                .is_initialized()
                .is_ok_and(|initialized| !initialized),
        };
        if !live {
            return Err("workspace_authority_changed".into());
        }
        Ok(())
    }
}

pub(super) struct WorkspaceMutation {
    service: Service,
    device: String,
    epoch: i64,
    generation: String,
    target: PathBuf,
    fence: Option<VaultFence>,
    deadline: Instant,
    cancellation: Option<tokio_util::sync::CancellationToken>,
}

impl WorkspaceMutation {
    pub(super) fn begin(
        s: &Service,
        device: String,
        epoch: i64,
        vault_epoch: u64,
        generation: &str,
        target: PathBuf,
    ) -> Result<Self, ApiError> {
        let deadline = Instant::now() + Duration::from_secs(180);
        let gate = Self {
            service: s.clone(),
            device,
            epoch,
            target,
            generation: generation.to_owned(),
            fence: Some(VaultFence::begin(s, vault_epoch, deadline)?),
            deadline,
            cancellation: None,
        };
        gate.check()?;
        Ok(gate)
    }

    pub(super) fn with_cancellation(
        mut self,
        cancellation: tokio_util::sync::CancellationToken,
    ) -> Self {
        self.cancellation = Some(cancellation);
        self
    }

    pub(super) fn check_locked(&self, auth: &Auth) -> Result<(), ApiError> {
        let core = self.service.core.state().core.orchestration.service();
        if self.service.cancel.is_cancelled()
            || Instant::now() >= self.deadline
            || self
                .cancellation
                .as_ref()
                .is_some_and(|token| token.is_cancelled())
            || !auth.has_capability(&self.device, super::auth::DeviceCapability::Operate)
            || core.generation() != self.generation
            || auth.handover_epoch(&self.device) != Some(self.epoch)
        {
            return Err("workspace_authority_changed".into());
        }
        let roots = self
            .service
            .runtime
            .authorized_workspace_roots(core.data_dir());
        if resolve_authorized_workspace_target(self.target.to_str().ok_or("path_denied")?, &roots)?
            != self.target
        {
            return Err("path_denied".into());
        }
        if let Some(fence) = &self.fence {
            fence.check(&self.service)?;
        }
        Ok(())
    }

    /// Database access may wait on the orchestration writer. That writer
    /// can itself need plugin admission. Never hold the admission mutex here.
    pub(super) fn with_authorized_device<T>(
        &self,
        action: impl FnOnce(&Auth) -> Result<T, ApiError>,
    ) -> Result<T, ApiError> {
        let auth = self
            .service
            .runtime
            .auth
            .lock()
            .map_err(|_| "workspace_authority_changed")?;
        self.check_locked(&auth)?;
        action(&auth)
    }

    pub(super) fn git_directory(&self, path: &str) -> Result<PathBuf, ApiError> {
        let roots = self.service.runtime.authorized_workspace_roots(
            self.service
                .core
                .state()
                .core
                .orchestration
                .service()
                .data_dir(),
        );
        let canonical = std::fs::canonicalize(path).map_err(|_| "path_denied")?;
        resolve_authorized_workspace_target(canonical.to_str().ok_or("path_denied")?, &roots)
    }

    /// Keep the device lock over a short admission/publication boundary, not
    /// over the work. Long processes must permit revocation to acquire it.
    pub(super) fn with_live<T>(
        &self,
        action: impl FnOnce() -> Result<T, ApiError>,
    ) -> Result<T, ApiError> {
        if self.fence.is_none() {
            return Err("workspace_authority_changed".into());
        }
        self.with_checked(action)
    }

    fn with_checked<T>(&self, action: impl FnOnce() -> Result<T, ApiError>) -> Result<T, ApiError> {
        let auth = self
            .service
            .runtime
            .auth
            .lock()
            .map_err(|_| "workspace_authority_changed")?;
        self.check_locked(&auth)?;
        match &self.fence {
            Some(fence) => fence.with_current(&self.service, action),
            None => action(),
        }
    }

    pub(super) fn check(&self) -> Result<(), ApiError> {
        self.with_checked(|| Ok(()))
    }

    /// Read-only inspect has no Vault-write permit (including while locked).
    /// Only these fixed git queries can use the private read gate.
    pub(super) fn inspect(
        s: &Service,
        device: String,
        epoch: i64,
        generation: &str,
        target: PathBuf,
    ) -> Result<super::orchestration_git::Baseline, ApiError> {
        let read = Self {
            service: s.clone(),
            device,
            epoch,
            generation: generation.into(),
            target: target.clone(),
            fence: None,
            deadline: Instant::now() + Duration::from_secs(10),
            cancellation: None,
        };
        super::orchestration_git::inspect_baseline(&read, &target)
    }

    /// No unmanaged `Command::output`: check authority at spawn, during
    /// execution and after confirmed process-tree exit. The bounded file
    /// avoids pipe-buffer deadlock while checking cancellation.
    pub(super) fn run_git(
        &self,
        mut command: Command,
        publishes: bool,
    ) -> Result<String, ApiError> {
        if self.fence.is_none() && publishes {
            return Err("workspace_authority_changed".into());
        }
        let mut output = tempfile::tempfile().map_err(|_| "git_commit_failed")?;
        command
            .stdout(Stdio::from(
                output.try_clone().map_err(|_| "git_commit_failed")?,
            ))
            .stderr(Stdio::null());
        let mut containment =
            ManagedProcessContainment::prepare(&mut command).map_err(|_| "git_commit_failed")?;
        // On Windows the process starts suspended: keep the gate over attach
        // as well as spawn so a revoked request cannot resume an unowned child.
        let (mut child, attached) = self.with_checked(|| {
            let child = command.spawn().map_err(|_| "git_commit_failed")?;
            let attached = containment.attach(&child).is_ok();
            Ok((child, attached))
        })?;
        if !attached {
            let _ = child.kill();
            containment.terminate();
            containment
                .terminate_confirmed(&mut child, Instant::now() + TERMINATION_TIMEOUT)
                .map_err(|_| "workspace_outcome_unresolved")?;
            return Err(if publishes {
                "workspace_outcome_unresolved"
            } else {
                "git_commit_failed"
            }
            .into());
        }
        let result = loop {
            if let Err(error) = self.check() {
                break Err(error);
            }
            if output.metadata().map_or(true, |m| m.len() > MAX_GIT_OUTPUT) {
                break Err("git_commit_failed".into());
            }
            match child.try_wait() {
                Ok(Some(status)) if status.success() => break Ok(()),
                Ok(Some(_)) => break Err("git_commit_failed".into()),
                Err(_) => break Err("workspace_outcome_unresolved".into()),
                Ok(None) => std::thread::sleep(Duration::from_millis(25)),
            }
        };
        containment
            .terminate_confirmed(&mut child, Instant::now() + TERMINATION_TIMEOUT)
            .map_err(|_| "workspace_outcome_unresolved")?;
        if publishes {
            result.map_err(|_| "workspace_outcome_unresolved")?;
            self.check().map_err(|_| "workspace_outcome_unresolved")?;
        } else {
            result?;
            self.check()?;
        }
        let output_error = if publishes {
            "workspace_outcome_unresolved"
        } else {
            "git_commit_failed"
        };
        let mut buffer = Vec::new();
        output.seek(SeekFrom::Start(0)).map_err(|_| output_error)?;
        output
            .take(MAX_GIT_OUTPUT + 1)
            .read_to_end(&mut buffer)
            .map_err(|_| output_error)?;
        if buffer.len() as u64 > MAX_GIT_OUTPUT {
            return Err(output_error.into());
        }
        Ok(String::from_utf8_lossy(&buffer).trim().to_owned())
    }
}
