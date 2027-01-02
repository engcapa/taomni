//! Shared Vault and shutdown guards for admitted wire mutations.
use super::contract::{ErrorCode, OrchestrationError};
use super::service::OrchestrationService;

impl super::contract::OrchestrationRequest {
    pub(super) fn requests_cline_probe(&self) -> bool {
        self.command == "platform.probe" && self.params.get("clineAcp").is_some()
    }

    pub(super) fn requests_usage_attribution(&self) -> bool {
        self.command == "usage.summary" && self.params.get("dispatchAttribution").is_some()
    }

    pub(super) fn requests_historical_review(&self) -> bool {
        matches!(
            self.command.as_str(),
            "review.annotate" | "review.resolve" | "review.discard" | "review.send"
        ) && (self.params.get("reanchor").is_some()
            || self.params.get("currentSnapshotId").is_some())
    }

    pub(super) fn requests_budget_history(&self) -> bool {
        self.command == "budget.status"
            && (self.params.get("historyBeforeMs").is_some()
                || self.params.get("historyReview").is_some())
    }

    /// Internal admission only. Keep the wire command and its read-only
    /// dispatch unchanged, including normal status during emergency stops.
    /// Paging a private ledger needs the original unlocked primary writer.
    pub(crate) fn authority_key(&self) -> &str {
        if self.requests_cline_probe() {
            super::cline_probe::AUTHORITY
        } else if self.requests_usage_attribution() {
            "usage.review_attribution"
        } else if self.command == "trigger.list" && self.params.get("webhookReceipts").is_some() {
            // Private counters require the original Vault epoch. The wire
            // command stays read-only and does not cache its response.
            "trigger.review_receipts"
        } else if self.requests_budget_history() {
            "budget.review_history"
        } else {
            &self.command
        }
    }
}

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
        "domain.execute" | "checkpoint.capture" | "checkpoint.restore" | "race.create"
    )
}
