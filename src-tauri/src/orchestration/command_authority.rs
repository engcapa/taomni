//! Shared Vault and shutdown guards for admitted wire mutations.
use super::contract::{ErrorCode, OrchestrationError};
use super::service::OrchestrationService;

pub(super) fn is_read_only_command(cmd: &str) -> bool {
    matches!(
        cmd,
        "run.list"
            | "task.list"
            | "events.since"
            | "settings.get"
            | "agent.catalog"
            | "platform.probe"
            | "usage.summary"
            | "budget.status"
            | "trigger.list"
            | "domain.probe"
            | "remote.settings_get"
            | "ssh.env_list"
            | "im.policy_list"
            | "mcp.grant_list"
            | "mcp.server_status"
    )
}

/// Safety-only stops/revocations retain their existing locked-Vault access.
pub(super) fn requires_unlocked_vault(cmd: &str) -> bool {
    !is_read_only_command(cmd)
        && !matches!(
            cmd,
            "worker.stop"
                | "worker.abandon"
                | "run.archive"
                | "mcp.grant_revoke"
                | "usage.scan_cancel"
                | "ssh.exec_disconnect"
        )
}

/// Call under the writer, before authorization, mutation or idempotent release.
/// The captured epoch belongs to this request and must not be replaced by the
/// latest epoch after waiting for the writer.
pub(super) fn verify_live_mutation(
    service: &OrchestrationService,
    command: &str,
    request_epoch: u64,
) -> Result<(), OrchestrationError> {
    if !is_read_only_command(command) && service.is_frozen() {
        return Err(OrchestrationError::new(
            ErrorCode::RuntimeUnavailable,
            false,
            "orch.error.runtimeShuttingDown",
        ));
    }
    if requires_unlocked_vault(command) {
        if service.is_vault_locked() {
            return Err(OrchestrationError::new(
                ErrorCode::VaultLocked,
                true,
                "orch.error.vaultLocked",
            ));
        }
        if service.vault_epoch() != request_epoch {
            return Err(OrchestrationError::new(
                ErrorCode::VaultLocked,
                false,
                "orch.error.vaultEpochChanged",
            ));
        }
    }
    Ok(())
}

/// Commands whose dispatch may already have applied a non-SQLite effect.
/// Their durable receipt must survive revocation during execution; the result
/// is not released with stale authority. All other mutations are rollback-safe
/// at the transaction boundary (including new, state-only wire commands).
pub(super) fn must_preserve_effect_receipt(command: &str) -> bool {
    matches!(
        command,
        "domain.execute"
            | "checkpoint.capture"
            | "checkpoint.restore"
            | "race.create"
            | "race.select"
    )
}
