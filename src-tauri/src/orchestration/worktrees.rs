//! Isolated worktree setup verification (O8), checkpoint capture (T4), and restore safety (T5) (§7 / TASK-08, 20b).

use super::contract::{ErrorCode, OrchestrationError};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorktreeSetupCommand {
    pub program: String,
    pub args: Vec<String>,
    pub relative_cwd: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorktreeConfig {
    pub setup: Vec<WorktreeSetupCommand>,
    #[serde(default)]
    pub copy_ignored: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SetupApprovalBinding {
    pub repo_root: String,
    pub base_commit: String,
    pub config_digest: String,
    pub environment_id: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CheckpointCompleteness {
    Complete,
    Partial,
    Inconsistent,
    Unavailable,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointRecord {
    pub checkpoint_id: String,
    pub thread_id: String,
    pub turn_id: String,
    pub git_ref: String,
    pub tree_oid: String,
    pub completeness: CheckpointCompleteness,
    pub skipped_paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RestoreSafetyContext {
    pub checkpoint_completeness: CheckpointCompleteness,
    pub has_live_or_unverifiable_process: bool,
    pub is_shared_checkout: bool,
    pub has_uncommitted_user_edits: bool,
    pub has_active_ancestor_or_child: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RestoreDecision {
    pub allow_in_place: bool,
    pub recommended_mode: String,
    pub blockers: Vec<String>,
}

const FORBIDDEN_IGNORED_FILES: &[&str] = &[".env", ".env.local", "id_rsa", "credentials.json"];

/// Parse & strictly validate `worktree.json` (§7) and return its SHA-256 digest.
pub fn parse_and_validate_worktree_config(
    raw: &str,
) -> Result<(WorktreeConfig, String), OrchestrationError> {
    if raw.len() > 64 * 1024 {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.worktreeConfigTooLarge",
        ));
    }
    let cfg: WorktreeConfig = serde_json::from_str(raw).map_err(|_| {
        OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.invalidWorktreeConfig",
        )
    })?;
    if cfg.setup.len() > 16 || cfg.copy_ignored.len() > 32 {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.worktreeConfigLimitsExceeded",
        ));
    }
    for cmd in &cfg.setup {
        if cmd.program.trim().is_empty()
            || cmd.relative_cwd.contains("..")
            || Path::new(&cmd.relative_cwd).is_absolute()
        {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.unsafeWorktreeSetup",
            ));
        }
    }
    for path in &cfg.copy_ignored {
        let lower = path.to_lowercase();
        if path.contains("..")
            || Path::new(path).is_absolute()
            || FORBIDDEN_IGNORED_FILES.iter().any(|f| lower.ends_with(f))
        {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.forbiddenIgnoredCopy",
            ));
        }
    }
    let mut hasher = Sha256::new();
    hasher.update(raw.as_bytes());
    Ok((cfg, hex::encode(hasher.finalize())))
}

/// Verify setup trust binding (O8): any change in digest, commit, repo, or environment rejects execution.
pub fn verify_setup_trust(
    approved: &SetupApprovalBinding,
    current_repo: &str,
    current_commit: &str,
    current_digest: &str,
    current_env: &str,
) -> Result<(), OrchestrationError> {
    if approved.repo_root != current_repo
        || approved.base_commit != current_commit
        || approved.config_digest != current_digest
        || approved.environment_id != current_env
    {
        return Err(OrchestrationError::new(
            ErrorCode::PreviewStale,
            false,
            "orch.error.setupTrustMismatch",
        ));
    }
    Ok(())
}

/// Evaluate checkpoint restore safety (T5 / §7): default is always new worktree; in-place requires clean proof.
pub fn evaluate_restore_safety(ctx: &RestoreSafetyContext) -> RestoreDecision {
    let mut blockers = Vec::new();
    if ctx.checkpoint_completeness != CheckpointCompleteness::Complete {
        blockers.push("checkpoint_not_complete".into());
    }
    if ctx.has_live_or_unverifiable_process {
        blockers.push("live_or_unverifiable_process".into());
    }
    if ctx.is_shared_checkout {
        blockers.push("shared_checkout".into());
    }
    if ctx.has_uncommitted_user_edits {
        blockers.push("uncommitted_user_edits".into());
    }
    if ctx.has_active_ancestor_or_child {
        blockers.push("active_ancestor_or_child".into());
    }
    let allow_in_place = blockers.is_empty();
    RestoreDecision {
        allow_in_place,
        recommended_mode: if allow_in_place {
            "new_worktree_or_in_place".into()
        } else {
            "new_worktree_only".into()
        },
        blockers,
    }
}

pub fn checkpoint_ref_name(thread_id: &str, turn_id: &str) -> String {
    format!("refs/taomni/checkpoints/{thread_id}/{turn_id}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worktree_config_rejects_credentials_and_setup_drift() {
        let bad = r#"{"setup":[],"copyIgnored":[".env"]}"#;
        assert_eq!(
            parse_and_validate_worktree_config(bad).unwrap_err().code,
            ErrorCode::ScopeDenied
        );
        let good = r#"{"setup":[{"program":"pnpm","args":["install"],"relativeCwd":"."}],"copyIgnored":["config.local.sample"]}"#;
        let (_, digest) = parse_and_validate_worktree_config(good).unwrap();
        let binding = SetupApprovalBinding {
            repo_root: "/repo".into(),
            base_commit: "abc123".into(),
            config_digest: digest.clone(),
            environment_id: "local".into(),
        };
        assert!(verify_setup_trust(&binding, "/repo", "abc123", &digest, "local").is_ok());
        assert_eq!(
            verify_setup_trust(&binding, "/repo", "def456", &digest, "local")
                .unwrap_err()
                .code,
            ErrorCode::PreviewStale
        );
    }

    #[test]
    fn restore_safety_blocks_in_place_on_partial_or_active_process() {
        let d = evaluate_restore_safety(&RestoreSafetyContext {
            checkpoint_completeness: CheckpointCompleteness::Partial,
            has_live_or_unverifiable_process: true,
            is_shared_checkout: false,
            has_uncommitted_user_edits: false,
            has_active_ancestor_or_child: false,
        });
        assert!(!d.allow_in_place);
        assert_eq!(d.recommended_mode, "new_worktree_only");
        assert!(d.blockers.contains(&"checkpoint_not_complete".to_string()));
        assert!(
            d.blockers
                .contains(&"live_or_unverifiable_process".to_string())
        );
    }
}
