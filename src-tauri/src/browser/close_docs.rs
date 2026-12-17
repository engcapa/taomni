//! Local-document snapshot and decision validation (extracted from close_guard.rs).

use super::close_guard::{CloseGuard, FrozenDoc, FrozenTab};
use super::model::*;
use std::collections::{HashMap, HashSet};

fn doc_detail(prefix: &str, suffix: &str) -> BrowserError {
    BrowserError::new(ErrorCode::PolicyDenied, false).detail(format!("{prefix}-doc-{suffix}"))
}

fn validate_doc_snapshots(
    tabs: &[FrozenTab],
    docs: &[LocalDocSnapshot],
    require_decision: bool,
) -> Result<Vec<FrozenDoc>, BrowserError> {
    let prefix = if require_decision {
        "transfer"
    } else {
        "close"
    };
    let local_by_tab: HashMap<&str, &FrozenTab> = tabs
        .iter()
        .filter(|tab| tab.local.is_some())
        .map(|tab| (tab.tab_id.as_str(), tab))
        .collect();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut frozen = Vec::with_capacity(local_by_tab.len());
    for snapshot in docs {
        let tab_id = snapshot.tab_id.as_str();
        let Some(tab) = local_by_tab.get(tab_id) else {
            return Err(doc_detail(prefix, "target"));
        };
        if !seen.insert(tab_id) {
            return Err(doc_detail(prefix, "duplicate"));
        }
        let Some(local) = tab.local.as_ref() else {
            return Err(doc_detail(prefix, "target"));
        };
        if snapshot.path != local.path && snapshot.path != local.canonical_path {
            return Err(doc_detail(prefix, "path"));
        }
        if snapshot.read_only != local.read_only {
            return Err(doc_detail(prefix, "readonly"));
        }
        if require_decision {
            match snapshot.decision.as_deref() {
                Some("saved") if local.read_only => {
                    return Err(BrowserError::new(ErrorCode::PolicyDenied, false)
                        .detail("transfer-doc-readonly"));
                }
                Some("saved") | Some("discarded") => {}
                Some("none") | None if !snapshot.dirty => {}
                _ => {
                    return Err(doc_detail(prefix, "decision"));
                }
            }
        }
        frozen.push(FrozenDoc {
            tab_id: tab.tab_id.clone(),
            path: local.path.clone(),
            edit_version: snapshot.edit_version,
            dirty: snapshot.dirty,
            read_only: local.read_only,
            can_save: !local.read_only,
        });
    }
    for tab in tabs {
        if tab.local.is_some() && !seen.contains(tab.tab_id.as_str()) {
            return Err(doc_detail(prefix, "missing"));
        }
    }
    // Keep frozen docs in frozen-tab order for deterministic output.
    frozen.sort_by_key(|doc| {
        tabs.iter()
            .position(|tab| tab.tab_id == doc.tab_id)
            .unwrap_or(usize::MAX)
    });
    Ok(frozen)
}

/// Validate main-window local-document snapshots for app exit.
///
/// The main browser surface may be unmounted (switched to Explorer) while
/// Core still owns the hidden main group. The shell then sends every dirty
/// document it holds without tab ids; snapshots are matched by canonical or
/// absolute path. Local tabs without a matching snapshot are clean.
pub(crate) fn validate_exit_main_docs(
    tabs: &[FrozenTab],
    docs: &[LocalDocSnapshot],
) -> Result<Vec<FrozenDoc>, BrowserError> {
    let local_tabs: Vec<&FrozenTab> = tabs.iter().filter(|tab| tab.local.is_some()).collect();
    let local_by_tab: HashMap<&str, &FrozenTab> = local_tabs
        .iter()
        .map(|tab| (tab.tab_id.as_str(), *tab))
        .collect();
    let mut frozen: Vec<FrozenDoc> = Vec::with_capacity(local_tabs.len());
    let mut seen: HashSet<String> = HashSet::new();
    for snapshot in docs {
        let matched = if let Some(tab) = local_by_tab.get(snapshot.tab_id.as_str()) {
            Some(*tab)
        } else {
            local_tabs.iter().copied().find(|tab| {
                let Some(local) = tab.local.as_ref() else {
                    return false;
                };
                !seen.contains(&tab.tab_id)
                    && (snapshot.path == local.path || snapshot.path == local.canonical_path)
            })
        };
        let Some(tab) = matched else {
            // Documents from unrelated viewer tabs are irrelevant to exit.
            continue;
        };
        if !seen.insert(tab.tab_id.clone()) {
            return Err(doc_detail("close", "duplicate"));
        }
        let Some(local) = tab.local.as_ref() else {
            continue;
        };
        if snapshot.path != local.path && snapshot.path != local.canonical_path {
            return Err(doc_detail("close", "path"));
        }
        let read_only = local.read_only || snapshot.read_only;
        frozen.push(FrozenDoc {
            tab_id: tab.tab_id.clone(),
            path: local.path.clone(),
            edit_version: snapshot.edit_version,
            dirty: snapshot.dirty,
            read_only,
            can_save: !read_only,
        });
    }
    for tab in &local_tabs {
        if seen.contains(&tab.tab_id) {
            continue;
        }
        let Some(local) = tab.local.as_ref() else {
            continue;
        };
        frozen.push(FrozenDoc {
            tab_id: tab.tab_id.clone(),
            path: local.path.clone(),
            edit_version: 0,
            dirty: false,
            read_only: local.read_only,
            can_save: !local.read_only,
        });
    }
    frozen.sort_by_key(|doc| {
        tabs.iter()
            .position(|tab| tab.tab_id == doc.tab_id)
            .unwrap_or(usize::MAX)
    });
    Ok(frozen)
}

/// Validate shell local-document snapshots for `close.prepare`.
pub(crate) fn validate_close_docs(
    tabs: &[FrozenTab],
    docs: &[LocalDocSnapshot],
) -> Result<Vec<FrozenDoc>, BrowserError> {
    validate_doc_snapshots(tabs, docs, false)
}

/// Validate shell local-document snapshots (with pre-collected decisions) for
/// destructive `transfer.prepare`.
pub(crate) fn validate_transfer_docs(
    tabs: &[FrozenTab],
    docs: &[LocalDocSnapshot],
) -> Result<Vec<FrozenDoc>, BrowserError> {
    validate_doc_snapshots(tabs, docs, true)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DecisionOutcome {
    Proceed,
    Cancelled,
}

/// Validate shell decisions for the frozen dirty/clean local documents.
pub(crate) fn validate_close_decisions(
    guard: &CloseGuard,
    decisions: &[LocalDocDecision],
) -> Result<DecisionOutcome, BrowserError> {
    let docs: HashMap<&str, &FrozenDoc> = guard
        .docs
        .iter()
        .map(|doc| (doc.tab_id.as_str(), doc))
        .collect();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut cancelled = false;
    for decision in decisions {
        let Some(doc) = docs.get(decision.tab_id.as_str()) else {
            return Err(
                BrowserError::new(ErrorCode::PolicyDenied, false).detail("close-decision-target")
            );
        };
        if !seen.insert(decision.tab_id.as_str()) {
            return Err(BrowserError::new(ErrorCode::PolicyDenied, false)
                .detail("close-decision-duplicate"));
        }
        if decision.edit_version != doc.edit_version {
            return Err(BrowserError::stale_owner("close-stale"));
        }
        match decision.decision.as_str() {
            "saved" => {
                if !doc.can_save {
                    return Err(
                        BrowserError::new(ErrorCode::PolicyDenied, false).detail("close-readonly")
                    );
                }
            }
            "discarded" => {}
            "cancelled" => cancelled = true,
            _ => {
                return Err(
                    BrowserError::new(ErrorCode::PolicyDenied, false).detail("close-decision")
                );
            }
        }
    }
    if cancelled {
        return Ok(DecisionOutcome::Cancelled);
    }
    for doc in &guard.docs {
        if doc.dirty && !seen.contains(doc.tab_id.as_str()) {
            return Err(
                BrowserError::new(ErrorCode::PolicyDenied, false).detail("close-decision-missing")
            );
        }
    }
    Ok(DecisionOutcome::Proceed)
}
