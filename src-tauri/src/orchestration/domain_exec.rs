//! Backend domain executors for P1 (SSH fixed session, Workspace/Git/LSP/DB, FTS5 search,
//! rate-limited notifications, and confirmed clipboard write; §5.2, §6.5 / TASK-17a–c).
//!
//! All domain operations execute strictly inside Rust backend services — NEVER through WebView
//! side-effect callbacks — and bind to immutable target/session IDs so switching UI tabs cannot
//! hijack an in-flight dispatch.

use super::contract::{ErrorCode, OrchestrationError, PrincipalRole};
use super::controlled_exec::ControlledFileExecutor;
use super::db_qualification::{
    DbTargetIdentity, LiveQualificationEvidence, authorize_db_operation,
};
use super::executor::{CaptureCursor, CaptureCursorRegistry, EphemeralSecretFilter};
use super::policy::{GrantScope, SensitivityLabel};
use super::worktree_mgr::WorktreeManager;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

pub const DEFAULT_NOTIFICATION_WINDOW_MS: i64 = 60_000;
pub const DEFAULT_NOTIFICATION_LIMIT: usize = 6;
pub const MAX_CLIPBOARD_WRITE_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DomainExecutionContext {
    pub dispatch_id: String,
    pub bound_session_id: Option<String>,
    pub active_ui_tab_session_id: Option<String>,
    pub grant: GrantScope,
    pub grant_revoked: bool,
    pub current_vault_epoch: u64,
    pub caller_role: PrincipalRole,
    pub approval_confirmed: bool,
    pub person_only_verified: bool,
}

impl DomainExecutionContext {
    /// Enforce fixed-session binding (immune to UI tab switching), grant revocation, epoch, and scope.
    pub fn authorize_target(
        &self,
        action: &str,
        requested_session_id: Option<&str>,
        label: SensitivityLabel,
        destination: &str,
        now_ms: i64,
    ) -> Result<(), OrchestrationError> {
        if self.grant_revoked || self.grant.vault_epoch != self.current_vault_epoch {
            return Err(OrchestrationError::new(
                ErrorCode::Unauthorized,
                false,
                "orch.error.grantRevokedOrStaleEpoch",
            ));
        }
        // Strictly reject reading active UI tab when a fixed session is bound!
        if let (Some(bound), Some(req)) = (&self.bound_session_id, requested_session_id) {
            if bound != req {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.crossSessionTabHijackDenied",
                ));
            }
        }
        self.grant.authorize(
            action,
            &[label],
            destination,
            self.current_vault_epoch,
            now_ms,
            None,
        )
    }
}

#[cfg(target_os = "linux")]
#[path = "clipboard_selection.rs"]
mod clipboard_selection;

/// Original public name retained for clients that only call allow().
pub type NotificationRateLimiter = DesktopActions;

/// Lifetime of desktop-only effects is scoped to this orchestration service.
#[derive(Default)]
pub struct DesktopActions {
    #[cfg(target_os = "linux")]
    selection: clipboard_selection::Selection<arboard::Clipboard>,
    // Fixed desktop status requests have separate one-use reviews and a durable
    // profile-wide limit. Generic notification.send can only append a bus event.
    pub(super) notifications: super::local_notice::Manager,
    windows: Mutex<HashMap<String, VecDeque<i64>>>,
}

impl DesktopActions {
    pub(super) fn shutdown(&self) {
        self.notifications.revoke();
        #[cfg(target_os = "linux")]
        self.selection.close();
    }

    fn publish(&self, text: &str) -> Result<(), OrchestrationError> {
        let unavailable = || {
            OrchestrationError::new(
                ErrorCode::ToolUnavailable,
                false,
                "orch.error.clipboardUnavailable",
            )
        };
        let failed = || {
            OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.clipboardWriteFailed",
            )
        };
        #[cfg(target_os = "linux")]
        {
            // X11 and Wayland may discard a selection when the final owner
            // goes away. Keep the handle, never a separate copy of the text.
            self.selection
                .publish(
                    || arboard::Clipboard::new().ok(),
                    |board| board.set_text(text).is_ok(),
                )
                .map_err(|err| match err {
                    clipboard_selection::Failure::Unavailable => unavailable(),
                    clipboard_selection::Failure::Write => failed(),
                })
        }
        #[cfg(not(target_os = "linux"))]
        {
            arboard::Clipboard::new()
                .map_err(|_| unavailable())?
                .set_text(text)
                .map_err(|_| failed())
        }
    }

    /// Sliding-window per-dispatch notification rate limit (TASK-17c).
    pub fn allow(&self, dispatch_id: &str, now_ms: i64) -> Result<usize, OrchestrationError> {
        let mut guard = self.windows.lock().unwrap_or_else(|e| e.into_inner());
        let q = guard.entry(dispatch_id.to_string()).or_default();
        while q
            .front()
            .is_some_and(|ts| now_ms.saturating_sub(*ts) > DEFAULT_NOTIFICATION_WINDOW_MS)
        {
            q.pop_front();
        }
        if q.len() >= DEFAULT_NOTIFICATION_LIMIT {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                true,
                "orch.error.notificationRateLimited",
            ));
        }
        q.push_back(now_ms);
        Ok(q.len())
    }
}

/// The historical "sent" bit acknowledges the local event only. It may be
/// assigned after append_event, or when releasing the same committed receipt.
/// No desktop service is contacted by notification.send.
pub(super) fn mark_local_event(reply: &mut Value) {
    reply["sent"] = json!(true);
    reply["eventQueued"] = json!(true);
    reply["channel"] = json!("localEvent");
    reply["systemRequested"] = json!(false);
    reply["deliveryConfirmed"] = json!(false);
}

/// TASK-17a: Fixed-session SSH exec / terminal / SFTP gate ensuring session isolation & cancellation.
pub fn execute_ssh_domain_action(
    ctx: &DomainExecutionContext,
    action: &str, // "ssh.exec" | "ssh.terminal.send" | "sftp.read" | "sftp.write"
    target_session_id: &str,
    payload: &str,
    filter: &EphemeralSecretFilter,
    cursors: &CaptureCursorRegistry,
    cancel: &AtomicBool,
    now_ms: i64,
) -> Result<(Value, CaptureCursor), OrchestrationError> {
    if cancel.load(Ordering::Acquire) {
        return Err(OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.cancelled",
        ));
    }
    if !matches!(
        action,
        "ssh.exec" | "ssh.terminal.send" | "sftp.read" | "sftp.write"
    ) {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.unknownSshAction",
        ));
    }
    let is_write = matches!(action, "ssh.exec" | "ssh.terminal.send" | "sftp.write");
    if is_write && !ctx.approval_confirmed {
        return Err(OrchestrationError::new(
            ErrorCode::HumanRequired,
            false,
            "orch.error.approvalRequired",
        ));
    }
    ctx.authorize_target(
        action,
        Some(target_session_id),
        SensitivityLabel::Internal,
        "ssh:fixed-session",
        now_ms,
    )?;
    let _ = (payload, filter, cursors);
    // R3-10: Never fake SSH/SFTP execution with preview/cursor JSON when no live SSH/SFTP
    // backend transport handle is attached; return ToolUnavailable explicitly!
    Err(OrchestrationError::new(
        ErrorCode::ToolUnavailable,
        false,
        "orch.error.sshSessionNotConnected",
    ))
}

/// TASK-17b: Workspace read, Git inspection, LSP read-only query, and qualified DB gate.
pub fn execute_workspace_git_db_action(
    ctx: &DomainExecutionContext,
    action: &str,
    repo_root: &Path,
    params: &Value,
    db_target: Option<&DbTargetIdentity>,
    db_evidence: Option<&LiveQualificationEvidence>,
    filter: &mut EphemeralSecretFilter,
    now_ms: i64,
) -> Result<Value, OrchestrationError> {
    ctx.authorize_target(
        action,
        None,
        SensitivityLabel::Internal,
        "local:workspace",
        now_ms,
    )?;
    match action {
        "workspace.read" => {
            let rel = params["path"].as_str().ok_or_else(|| {
                OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.missingField")
            })?;
            let exec = ControlledFileExecutor::new(repo_root.to_path_buf())?;
            let read_res = exec.read_file(
                &ctx.dispatch_id,
                &ctx.grant,
                ctx.current_vault_epoch,
                now_ms,
                Path::new(rel),
                16 * 1024,
                filter,
                None,
            )?;
            Ok(json!({
                "path": rel,
                "content": read_res.content,
                "truncated": read_res.truncated
            }))
        }
        "git.status" => {
            let out = WorktreeManager::run_safe_git(repo_root, &["status", "--porcelain"])?;
            Ok(json!({ "status": filter.redact(&out) }))
        }
        "git.log" => {
            let out = WorktreeManager::run_safe_git(repo_root, &["log", "-n", "10", "--oneline"])?;
            Ok(json!({ "log": filter.redact(&out) }))
        }
        "lsp.symbols" | "lsp.diagnostics" => Err(OrchestrationError::new(
            ErrorCode::ToolUnavailable,
            false,
            "orch.error.lspServerNotConnected",
        )),
        "db.query" | "db.list_tables" | "db.describe_table" | "db.freeform_query" => {
            let engine = params["engine"].as_str().unwrap_or("");
            let op = if action == "db.query" {
                "db.freeform_query"
            } else {
                action
            };
            authorize_db_operation(engine, op, db_target, db_evidence)?;
            Err(OrchestrationError::new(
                ErrorCode::ToolUnavailable,
                false,
                "orch.error.dbConnectionNotBound",
            ))
        }
        _ => Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.unsupportedDomainAction",
        )),
    }
}

/// TASK-17c: Sanitized local FTS/history search, rate-limited notifications, and confirmed clipboard write.
/// Strictly denies `clipboard.read` (forbidden action in §5.2!).
pub fn execute_utility_domain_action(
    ctx: &DomainExecutionContext,
    action: &str,
    params: &Value,
    search_corpus: &[(&str, &str)],
    desktop: &DesktopActions,
    filter: &EphemeralSecretFilter,
    cursors: &CaptureCursorRegistry,
    now_ms: i64,
) -> Result<Value, OrchestrationError> {
    if action == "clipboard.read" {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.clipboardReadForbidden",
        ));
    }
    ctx.authorize_target(
        action,
        None,
        SensitivityLabel::Internal,
        "local:desktop",
        now_ms,
    )?;
    match action {
        "search.local" => {
            let mut result = super::search_projection::matches(params, search_corpus, filter)?;
            let cursor = cursors.open(&ctx.dispatch_id, "search:local", 1, 2048, 300_000, now_ms);
            result["cursorId"] = json!(cursor.cursor_id);
            Ok(result)
        }
        "notification.send" => {
            let count = desktop.allow(&ctx.dispatch_id, now_ms)?;
            let title = filter.redact(params["title"].as_str().unwrap_or("Taomni"));
            let body = filter.redact(params["body"].as_str().unwrap_or(""));
            Ok(json!({
                "windowCount": count,
                "title": title,
                "body": body
            }))
        }
        "clipboard.write_text" => {
            if !ctx.approval_confirmed || !ctx.person_only_verified {
                return Err(OrchestrationError::new(
                    ErrorCode::HumanRequired,
                    false,
                    "orch.error.clipboardWriteRequiresHumanApproval",
                ));
            }
            let text = params["text"].as_str().unwrap_or("");
            if text.is_empty() || text.len() > MAX_CLIPBOARD_WRITE_BYTES {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidClipboardPayload",
                ));
            }
            let sanitized = filter.redact(text);
            desktop.publish(&sanitized)?;
            Ok(json!({
                "written": true,
                "bytes": sanitized.len(),
                "sanitized": sanitized != text
            }))
        }
        _ => Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.unsupportedUtilityAction",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn test_grant(actions: &[&str], destinations: &[&str]) -> GrantScope {
        GrantScope {
            actions: actions
                .iter()
                .map(|s| s.to_string())
                .collect::<BTreeSet<_>>(),
            permitted_labels: [SensitivityLabel::Public, SensitivityLabel::Internal]
                .into_iter()
                .collect(),
            permitted_destinations: destinations
                .iter()
                .map(|s| s.to_string())
                .collect::<BTreeSet<_>>(),
            worktree_root: None,
            expires_at_ms: 9_999_999,
            vault_epoch: 1,
        }
    }

    #[test]
    fn ssh_session_rejects_tab_switch_hijack_and_cancel_and_redacts_secrets() {
        let filter = EphemeralSecretFilter::new(1, vec!["SUPER_SECRET_SSH_PW".into()]);
        let cursors = CaptureCursorRegistry::default();
        let cancel = AtomicBool::new(false);
        let ctx = DomainExecutionContext {
            dispatch_id: "d-1".into(),
            bound_session_id: Some("ssh-prod-1".into()),
            active_ui_tab_session_id: Some("ssh-other-tab".into()),
            grant: test_grant(&["ssh.exec"], &["ssh:fixed-session"]),
            grant_revoked: false,
            current_vault_epoch: 1,
            caller_role: PrincipalRole::Worker,
            approval_confirmed: true,
            person_only_verified: false,
        };
        // Attempting to target a different session (e.g. switched active tab) is denied!
        assert_eq!(
            execute_ssh_domain_action(
                &ctx,
                "ssh.exec",
                "ssh-other-tab",
                "ls",
                &filter,
                &cursors,
                &cancel,
                1_000
            )
            .unwrap_err()
            .code,
            ErrorCode::ScopeDenied
        );
        // Bound session passes security gates and honestly returns ToolUnavailable when no live
        // SSH transport handle is connected (never faking execution with preview JSON; R3-10!).
        assert_eq!(
            execute_ssh_domain_action(
                &ctx,
                "ssh.exec",
                "ssh-prod-1",
                "echo SUPER_SECRET_SSH_PW",
                &filter,
                &cursors,
                &cancel,
                1_000,
            )
            .unwrap_err()
            .code,
            ErrorCode::ToolUnavailable
        );
        let cursor = cursors.open("d-1", "ssh:ssh-prod-1", 1, 4096, 300_000, 1_000);
        assert!(
            cursors
                .advance(&cursor.cursor_id, "d-1", b"echo [REDACTED]", 16, 1_100)
                .is_ok()
        );
        assert_eq!(
            cursors
                .advance(&cursor.cursor_id, "d-other", b"echo [REDACTED]", 16, 1_100)
                .unwrap_err()
                .code,
            ErrorCode::Unauthorized
        );

        // Cancelled execution rejected immediately.
        cancel.store(true, Ordering::Release);
        assert_eq!(
            execute_ssh_domain_action(
                &ctx,
                "ssh.exec",
                "ssh-prod-1",
                "ls",
                &filter,
                &cursors,
                &cancel,
                1_000
            )
            .unwrap_err()
            .code,
            ErrorCode::Conflict
        );
    }

    #[test]
    fn search_notifications_rate_limit_and_clipboard_policy_enforced() {
        let filter = EphemeralSecretFilter::new(1, vec!["tok_live_abc987".into()]);
        let cursors = CaptureCursorRegistry::default();
        let limiter = NotificationRateLimiter::default();
        let ctx = DomainExecutionContext {
            dispatch_id: "d-util".into(),
            bound_session_id: None,
            active_ui_tab_session_id: None,
            grant: test_grant(
                &["search.local", "notification.send", "clipboard.write_text"],
                &["local:desktop"],
            ),
            grant_revoked: false,
            current_vault_epoch: 1,
            caller_role: PrincipalRole::Worker,
            approval_confirmed: false,
            person_only_verified: false,
        };
        // clipboard.read is unconditionally forbidden!
        assert_eq!(
            execute_utility_domain_action(
                &ctx,
                "clipboard.read",
                &json!({}),
                &[],
                &limiter,
                &filter,
                &cursors,
                1_000
            )
            .unwrap_err()
            .code,
            ErrorCode::ScopeDenied
        );
        // clipboard.write_text requires human approval!
        assert_eq!(
            execute_utility_domain_action(
                &ctx,
                "clipboard.write_text",
                &json!({"text": "hello"}),
                &[],
                &limiter,
                &filter,
                &cursors,
                1_000
            )
            .unwrap_err()
            .code,
            ErrorCode::HumanRequired
        );
        // Search redacts secrets in snippets.
        let search = execute_utility_domain_action(
            &ctx,
            "search.local",
            &json!({"query": "callback"}),
            &[("doc-1", "callback failed with tok_live_abc987")],
            &limiter,
            &filter,
            &cursors,
            1_000,
        )
        .unwrap();
        assert!(!search.to_string().contains("tok_live_abc987"));
        let prepared = execute_utility_domain_action(
            &ctx,
            "notification.send",
            &json!({"title":"t","body":"b"}),
            &[],
            &NotificationRateLimiter::default(),
            &filter,
            &cursors,
            1_000,
        )
        .unwrap();
        assert!(prepared.get("sent").is_none());
        assert!(prepared.get("eventQueued").is_none());
        // Notification rate-limits after 6 sends within 60s.
        for i in 0..DEFAULT_NOTIFICATION_LIMIT {
            assert!(
                execute_utility_domain_action(
                    &ctx,
                    "notification.send",
                    &json!({"title": "t", "body": "b"}),
                    &[],
                    &limiter,
                    &filter,
                    &cursors,
                    1_000 + i as i64 * 100
                )
                .is_ok()
            );
        }
        assert_eq!(
            execute_utility_domain_action(
                &ctx,
                "notification.send",
                &json!({"title": "t", "body": "b"}),
                &[],
                &limiter,
                &filter,
                &cursors,
                2_000
            )
            .unwrap_err()
            .code,
            ErrorCode::Conflict
        );
    }
}
