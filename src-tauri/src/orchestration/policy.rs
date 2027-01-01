//! Executable authorization, scope intersection, sensitivity labels, and platform capability probe (§5.2, §6.1 / TASK-07).

use super::contract::{ErrorCode, OrchestrationError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum SensitivityLabel {
    Public,
    Internal,
    Confidential,
    Restricted,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityLevel {
    Supported,
    Unsupported,
    Unverified,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlatformIsolationProbe {
    pub platform: String,
    pub process_tree_control: CapabilityLevel,
    pub filesystem_sandbox: CapabilityLevel,
    pub network_isolation: CapabilityLevel,
    pub evidence_version: String,
    pub notes: Vec<String>,
}

impl PlatformIsolationProbe {
    fn passive(os: &str, arch: &str, notes: Vec<String>) -> Self {
        Self {
            platform: format!("{os}-{arch}"),
            process_tree_control: CapabilityLevel::Unverified,
            filesystem_sandbox: CapabilityLevel::Unverified,
            network_isolation: CapabilityLevel::Unverified,
            evidence_version: "probe.v2".into(),
            notes,
        }
    }

    /// Probe current OS isolation primitives without making unproven security claims (§5.2).
    pub fn probe_current_host() -> Self {
        #[cfg(target_os = "linux")]
        let notes = {
            let has_bwrap = std::path::Path::new(super::linux_sandbox::BWRAP).is_file();
            let user_ns = std::fs::read_to_string("/proc/sys/kernel/unprivileged_userns_clone")
                .map(|s| s.trim() == "1")
                .unwrap_or(false);
            // Installed tools alone do not prove that this process can enforce a sandbox.
            let mut notes = Vec::new();
            if !has_bwrap {
                notes
                    .push("bubblewrap (bwrap) not detected; sensitive isolation restricted".into());
            }
            if !user_ns {
                notes.push("unprivileged user namespaces disabled".into());
            }
            notes
        };
        #[cfg(target_os = "macos")]
        let notes = vec![
            "macOS owned process groups and parent-death watchdog are not a full filesystem/network sandbox; managed external actors remain disabled".into(),
        ];
        #[cfg(target_os = "windows")]
        let notes = vec![
            "Windows suspended Job Object assignment covers process ownership only; AppContainer/ACL/network enforcement must be verified".into(),
        ];
        // Under emulation the report still belongs to the running Core binary.
        // A target label alone proves no host isolation or executor capability.
        Self::passive(std::env::consts::OS, std::env::consts::ARCH, notes)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GrantScope {
    pub actions: BTreeSet<String>,
    pub permitted_labels: BTreeSet<SensitivityLabel>,
    pub permitted_destinations: BTreeSet<String>,
    pub worktree_root: Option<String>,
    pub expires_at_ms: i64,
    pub vault_epoch: u64,
}

impl GrantScope {
    /// Compute `effective = requested ∩ parent ∩ run_policy ∩ executor_capability` (§6.1).
    /// Expiry is `min(...)`. Never allows privilege escalation.
    pub fn intersect(&self, other: &GrantScope) -> GrantScope {
        let mut actions: BTreeSet<String> =
            self.actions.intersection(&other.actions).cloned().collect();
        let permitted_labels = self
            .permitted_labels
            .intersection(&other.permitted_labels)
            .copied()
            .collect();
        let permitted_destinations = self
            .permitted_destinations
            .intersection(&other.permitted_destinations)
            .cloned()
            .collect();
        let worktree_root = match (&self.worktree_root, &other.worktree_root) {
            (Some(a), Some(b)) if a == b => Some(a.clone()),
            (Some(a), None) => Some(a.clone()),
            (None, Some(b)) => Some(b.clone()),
            (None, None) => None,
            _ => {
                actions.clear();
                None
            }
        };
        if self.vault_epoch != other.vault_epoch {
            actions.clear();
        }
        GrantScope {
            actions,
            permitted_labels,
            permitted_destinations,
            worktree_root,
            expires_at_ms: self.expires_at_ms.min(other.expires_at_ms),
            vault_epoch: self.vault_epoch,
        }
    }

    /// Verify that an operation is covered by the effective grant (§6.1).
    pub fn authorize(
        &self,
        action: &str,
        labels: &[SensitivityLabel],
        destination: &str,
        current_vault_epoch: u64,
        now_ms: i64,
        target_path: Option<&Path>,
    ) -> Result<(), OrchestrationError> {
        if now_ms >= self.expires_at_ms {
            return Err(OrchestrationError::new(
                ErrorCode::Expired,
                false,
                "orch.error.grantExpired",
            ));
        }
        if self.vault_epoch != current_vault_epoch {
            return Err(OrchestrationError::new(
                ErrorCode::VaultLocked,
                false,
                "orch.error.vaultEpochChanged",
            ));
        }
        if !self.actions.contains(action) {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.actionNotPermitted",
            ));
        }
        if !self.permitted_destinations.contains(destination) {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.destinationNotPermitted",
            ));
        }
        for label in labels {
            if !self.permitted_labels.contains(label) {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.sensitivityLabelDenied",
                ));
            }
        }
        if action.starts_with("worktree:")
            && (self.worktree_root.is_none() || target_path.is_none())
        {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.missingPathScope",
            ));
        }
        if let (Some(root), Some(path)) = (&self.worktree_root, target_path) {
            if !path_within_root(Path::new(root), path) {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.pathOutsideWorktree",
                ));
            }
        }
        Ok(())
    }
}

/// Strict component-wise path containment check preventing `..` escapes (§6.5).
pub fn path_within_root(root: &Path, candidate: &Path) -> bool {
    use std::path::Component;
    let mut norm_root = std::path::PathBuf::new();
    for comp in root.components() {
        match comp {
            Component::ParentDir => {
                norm_root.pop();
            }
            Component::CurDir => {}
            other => norm_root.push(other.as_os_str()),
        }
    }
    let mut norm_cand = std::path::PathBuf::new();
    for comp in candidate.components() {
        match comp {
            Component::ParentDir => return false,
            Component::CurDir => {}
            other => norm_cand.push(other.as_os_str()),
        }
    }
    norm_cand.starts_with(&norm_root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r2281_passive_reports_identify_six_core_targets_without_granting_isolation() {
        for (os, arch, target) in [
            ("windows", "x86_64", "windows-x86_64"),
            ("windows", "aarch64", "windows-aarch64"),
            ("linux", "x86_64", "linux-x86_64"),
            ("linux", "aarch64", "linux-aarch64"),
            ("macos", "x86_64", "macos-x86_64"),
            ("macos", "aarch64", "macos-aarch64"),
        ] {
            let probe = PlatformIsolationProbe::passive(os, arch, vec!["passive".into()]);
            assert_eq!(
                serde_json::to_value(probe).unwrap(),
                serde_json::json!({
                    "platform": target,
                    "evidenceVersion": "probe.v2",
                    "processTreeControl": "unverified",
                    "filesystemSandbox": "unverified",
                    "networkIsolation": "unverified",
                    "notes": ["passive"]
                })
            );
        }
    }

    fn scope(
        actions: &[&str],
        labels: &[SensitivityLabel],
        dests: &[&str],
        exp: i64,
    ) -> GrantScope {
        GrantScope {
            actions: actions.iter().map(|s| (*s).into()).collect(),
            permitted_labels: labels.iter().copied().collect(),
            permitted_destinations: dests.iter().map(|s| (*s).into()).collect(),
            worktree_root: Some("/repo/.worktrees/t1".into()),
            expires_at_ms: exp,
            vault_epoch: 1,
        }
    }

    fn review_local_read(grant: &GrantScope, epoch: u64, path: &str) -> bool {
        grant
            .authorize(
                "worktree:read",
                &[SensitivityLabel::Public],
                "local",
                epoch,
                2_000,
                Some(Path::new(path)),
            )
            .is_ok()
    }

    #[test]
    fn review_disjoint_worktree_roots_have_no_shared_read_permission() {
        let parent = scope(
            &["worktree:read"],
            &[SensitivityLabel::Public],
            &["local"],
            5_000,
        );
        let mut child = parent.clone();
        child.worktree_root = Some("/repo/.worktrees/t2".into());
        let target = "/repo/.worktrees/t2/README.md";
        assert!(review_local_read(&child, 1, target));
        assert!(!review_local_read(&parent, 1, target));
        assert!(!review_local_read(&child.intersect(&parent), 1, target));
    }

    #[test]
    fn review_intersection_cannot_renew_an_expired_vault_generation() {
        let parent = scope(
            &["worktree:read"],
            &[SensitivityLabel::Public],
            &["local"],
            5_000,
        );
        let mut child = parent.clone();
        child.vault_epoch = 2;
        let target = "/repo/.worktrees/t1/README.md";
        assert!(!review_local_read(&parent, 2, target));
        assert!(review_local_read(&child, 2, target));
        assert!(!review_local_read(&child.intersect(&parent), 2, target));
    }

    #[test]
    fn child_cannot_escalate_beyond_parent_scope() {
        let parent = scope(
            &["worktree:read", "worktree:write"],
            &[SensitivityLabel::Public, SensitivityLabel::Internal],
            &["local"],
            5_000,
        );
        let requested = scope(
            &["worktree:read", "git:push"],
            &[SensitivityLabel::Public, SensitivityLabel::Restricted],
            &["local", "github"],
            9_000,
        );
        let eff = requested.intersect(&parent);
        assert!(eff.actions.contains("worktree:read"));
        assert!(!eff.actions.contains("git:push"));
        assert!(!eff.permitted_labels.contains(&SensitivityLabel::Restricted));
        assert!(!eff.permitted_destinations.contains("github"));
        assert_eq!(eff.expires_at_ms, 5_000);

        // Verify denied actions and path traversal escapes fail.
        assert_eq!(
            eff.authorize(
                "git:push",
                &[SensitivityLabel::Public],
                "local",
                1,
                2_000,
                None
            )
            .unwrap_err()
            .code,
            ErrorCode::ScopeDenied
        );
        assert_eq!(
            eff.authorize(
                "worktree:read",
                &[SensitivityLabel::Public],
                "local",
                1,
                2_000,
                Some(Path::new("/repo/.worktrees/t1/../../etc/passwd"))
            )
            .unwrap_err()
            .code,
            ErrorCode::ScopeDenied
        );
        // Vault epoch mismatch fails with VAULT_LOCKED.
        assert_eq!(
            eff.authorize(
                "worktree:read",
                &[SensitivityLabel::Public],
                "local",
                2,
                2_000,
                None
            )
            .unwrap_err()
            .code,
            ErrorCode::VaultLocked
        );
    }
}
