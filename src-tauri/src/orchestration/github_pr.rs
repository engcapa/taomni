//! Manual GitHub PR/CI operations (TASK-20d) plus PTY fallback & read-only provider-native
//! subagent projections (TASK-20a / O5, O9, T2).
//!
//! - Separate `operationId` & approval per step (`commit`, `push`, `create_pr`).
//! - Head drift invalidates stale previews/approvals (`PreviewStale`).
//! - Lost responses query remote lookup first before retrying.
//! - Auto-merge (`pr.merge`) is strictly denied.
//! - `provider_native` subagents are read-only projections that NEVER create Dispatch/Budget/Grants.

use super::adapters::IncrementalOscParser;
use super::contract::{ErrorCode, OrchestrationError};
use super::worktree_mgr::WorktreeManager;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::path::Path;
use uuid::Uuid;

/// Read-only projection of a provider-native subagent (O5 / T2 / TASK-20a).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProviderNativeSubagentProjection {
    pub origin: String, // always "provider_native"
    pub parent_dispatch_id: String,
    pub subagent_id: String,
    pub label: String,
    pub status: String,
}

impl ProviderNativeSubagentProjection {
    pub fn new(
        parent_dispatch_id: impl Into<String>,
        subagent_id: impl Into<String>,
        label: impl Into<String>,
        status: impl Into<String>,
    ) -> Self {
        Self {
            origin: "provider_native".into(),
            parent_dispatch_id: parent_dispatch_id.into(),
            subagent_id: subagent_id.into(),
            label: label.into(),
            status: status.into(),
        }
    }

    /// Guard ensuring `provider_native` subagents NEVER create independent Dispatch, Budget, or Grants.
    pub fn deny_independent_scheduling(&self) -> Result<(), OrchestrationError> {
        if self.origin == "provider_native" {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.providerNativeReadOnly",
            ));
        }
        Ok(())
    }
}

/// PTY fallback status extractor (O9 / TASK-20a): OSC output is strictly UI hint only —
/// NEVER used as authorization, idle proof, or completion receipt!
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PtyHintOutput {
    pub plain_text: String,
    pub osc_hints: Vec<String>,
    pub ui_hint_only: bool,
    pub proves_idle: bool,
    pub grants_authority: bool,
}

pub struct PtyFallbackSession {
    parser: IncrementalOscParser,
}

impl Default for PtyFallbackSession {
    fn default() -> Self {
        Self {
            parser: IncrementalOscParser::new(512),
        }
    }
}

impl PtyFallbackSession {
    pub fn feed_chunk(&mut self, chunk: &str) -> PtyHintOutput {
        let (plain_text, osc_hints) = self.parser.feed(chunk);
        PtyHintOutput {
            plain_text,
            osc_hints,
            ui_hint_only: true,
            proves_idle: false,
            grants_authority: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrStepPreview {
    pub step: String, // "commit" | "push" | "create_pr"
    pub operation_id: String,
    pub requires_separate_approval: bool,
    pub head_oid: String,
    pub preview_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrPlanPreview {
    pub repo_root: String,
    pub branch: String,
    pub base_ref: String,
    pub head_oid: String,
    pub title: String,
    pub changed_files: Vec<String>,
    pub auto_merge_allowed: bool,
    pub steps: Vec<PrStepPreview>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RemotePrLookup {
    pub exists: bool,
    pub pr_number: Option<u64>,
    pub head_oid: Option<String>,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum LostResponseOutcome {
    ConfirmedExisting { pr_number: u64, url: String },
    ConfirmedAbsentSafeToReplan,
    UnknownNeedsManualCheck,
}

/// Preview manual GitHub PR steps from a real Git worktree with independent operation IDs (TASK-20d).
pub fn preview_manual_pr_plan(
    repo_root: &Path,
    base_ref: &str,
    title: &str,
) -> Result<PrPlanPreview, OrchestrationError> {
    let head_oid = WorktreeManager::run_safe_git(repo_root, &["rev-parse", "HEAD"])?;
    let branch = WorktreeManager::run_safe_git(repo_root, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    let diff_files_raw = WorktreeManager::run_safe_git(
        repo_root,
        &["diff", "--name-only", &format!("{base_ref}...HEAD")],
    )
    .unwrap_or_default();
    let changed_files: Vec<String> = diff_files_raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(ToOwned::to_owned)
        .collect();

    let steps = ["commit", "push", "create_pr"]
        .into_iter()
        .map(|step| {
            let op_id = format!(
                "op-pr-{step}-{}",
                &Uuid::new_v4().simple().to_string()[..12]
            );
            let hash = hex::encode(Sha256::digest(
                json!({
                    "step": step,
                    "branch": branch,
                    "baseRef": base_ref,
                    "headOid": head_oid,
                    "title": title
                })
                .to_string()
                .as_bytes(),
            ));
            PrStepPreview {
                step: step.into(),
                operation_id: op_id,
                requires_separate_approval: true,
                head_oid: head_oid.clone(),
                preview_hash: hash,
            }
        })
        .collect();

    Ok(PrPlanPreview {
        repo_root: repo_root.to_string_lossy().into_owned(),
        branch,
        base_ref: base_ref.to_string(),
        head_oid,
        title: title.to_string(),
        changed_files,
        auto_merge_allowed: false,
        steps,
    })
}

/// Reject stale PR/push approvals when local HEAD has moved since preview (TASK-20d).
pub fn verify_pr_head_unchanged(
    repo_root: &Path,
    expected_head_oid: &str,
) -> Result<(), OrchestrationError> {
    let current = WorktreeManager::run_safe_git(repo_root, &["rev-parse", "HEAD"])?;
    if current != expected_head_oid {
        return Err(OrchestrationError::new(
            ErrorCode::PreviewStale,
            false,
            "orch.error.prHeadDrifted",
        )
        .with_details(json!({ "expected": expected_head_oid, "current": current })));
    }
    Ok(())
}

/// Strictly deny auto-merge in all P1/P2 orchestration paths (TASK-20d / AC-18).
pub fn guard_pr_action(action: &str) -> Result<(), OrchestrationError> {
    if action == "pr.merge" || action == "pr.auto_merge" {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.prAutoMergeForbidden",
        ));
    }
    Ok(())
}

/// Reconcile a lost `create_pr` response by checking remote state first (never blindly duplicate PR!).
pub fn reconcile_lost_pr_response(
    expected_head_oid: &str,
    remote: Option<&RemotePrLookup>,
) -> LostResponseOutcome {
    let Some(r) = remote else {
        return LostResponseOutcome::UnknownNeedsManualCheck;
    };
    if r.exists {
        if r.head_oid.as_deref() == Some(expected_head_oid) {
            if let (Some(num), Some(url)) = (r.pr_number, r.url.clone()) {
                return LostResponseOutcome::ConfirmedExisting {
                    pr_number: num,
                    url,
                };
            }
        }
        return LostResponseOutcome::UnknownNeedsManualCheck;
    }
    LostResponseOutcome::ConfirmedAbsentSafeToReplan
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn pr_preview_separates_approvals_invalidates_on_head_drift_blocks_automerge_and_reconciles() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        for args in [
            vec!["init", "-q", "-b", "main"],
            vec!["config", "user.name", "QA"],
            vec!["config", "user.email", "qa@example.invalid"],
        ] {
            assert!(
                Command::new("git")
                    .current_dir(&repo)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        std::fs::write(repo.join("a.txt"), "base\n").unwrap();
        assert!(
            Command::new("git")
                .current_dir(&repo)
                .args(["add", "a.txt"])
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .current_dir(&repo)
                .args(["commit", "-qm", "base"])
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .current_dir(&repo)
                .args(["checkout", "-qb", "feat/fix"])
                .status()
                .unwrap()
                .success()
        );
        std::fs::write(repo.join("a.txt"), "v2\n").unwrap();
        assert!(
            Command::new("git")
                .current_dir(&repo)
                .args(["add", "a.txt"])
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .current_dir(&repo)
                .args(["commit", "-qm", "fix"])
                .status()
                .unwrap()
                .success()
        );

        let preview = preview_manual_pr_plan(&repo, "main", "Fix payment callback").unwrap();
        assert!(!preview.auto_merge_allowed);
        assert_eq!(preview.steps.len(), 3);
        assert_eq!(preview.changed_files, vec!["a.txt"]);
        assert!(verify_pr_head_unchanged(&repo, &preview.head_oid).is_ok());

        // Move HEAD -> old preview becomes PreviewStale!
        std::fs::write(repo.join("a.txt"), "v3\n").unwrap();
        assert!(
            Command::new("git")
                .current_dir(&repo)
                .args(["add", "a.txt"])
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .current_dir(&repo)
                .args(["commit", "-qm", "amend"])
                .status()
                .unwrap()
                .success()
        );
        assert_eq!(
            verify_pr_head_unchanged(&repo, &preview.head_oid)
                .unwrap_err()
                .code,
            ErrorCode::PreviewStale
        );

        // Auto-merge blocked.
        assert_eq!(
            guard_pr_action("pr.merge").unwrap_err().code,
            ErrorCode::ScopeDenied
        );

        // Lost response checks remote lookup first!
        assert_eq!(
            reconcile_lost_pr_response(
                &preview.head_oid,
                Some(&RemotePrLookup {
                    exists: true,
                    pr_number: Some(42),
                    head_oid: Some(preview.head_oid.clone()),
                    url: Some("https://github.com/org/repo/pull/42".into()),
                })
            ),
            LostResponseOutcome::ConfirmedExisting {
                pr_number: 42,
                url: "https://github.com/org/repo/pull/42".into(),
            }
        );

        // TASK-20a guards: provider_native read-only & PTY fallback hints only.
        let sub = ProviderNativeSubagentProjection::new("disp-1", "sub-9", "Explore", "running");
        assert_eq!(
            sub.deny_independent_scheduling().unwrap_err().code,
            ErrorCode::ScopeDenied
        );
        let mut pty = PtyFallbackSession::default();
        let out = pty.feed_chunk("ready \x1b]99;idle\x07");
        assert!(out.ui_hint_only);
        assert!(!out.proves_idle);
        assert!(!out.grants_authority);
    }
}
