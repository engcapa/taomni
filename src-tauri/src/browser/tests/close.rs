//! R02 close guard / coordinator tests: frozen batch, save/discard/cancel
//! decisions, background dirty local HTML, platform leave protection, stale
//! rejection, recent-closed rules and temp ownership.

use super::guard_support::*;
use super::harness::{Harness, LeaseRef};
use crate::browser::model::*;
use crate::browser::view_transport::TransportCall;
use std::path::Path;

#[test]
fn close_batch_cancel_keeps_tabs_recent_closed_sessions_and_temp_ownership() {
    let (h, lease, mock) = main_with_mock(true);
    let (temp_tab, _temp_token, temp_path) =
        open_temp_local(&h, &lease, "mail.html", "<p>mail</p>");
    let local1 = open_local(&h, &lease, "one.html", "<p>one</p>");
    let local2 = open_local(&h, &lease, "two.html", "<p>two</p>");
    let web1 = h.open_url(&lease, "https://example.org/one", "One");
    let _web2 = h.open_url(&lease, "https://example.org/two", "Two");
    assert!(
        h.apply(
            "main",
            &lease,
            BrowserAction::Select {
                tab_id: web1.clone()
            }
        )
        .accepted
    );
    let before = group_tab_ids(&h, &lease);
    assert_eq!(before.len(), 6);
    let active_before = h.snapshot("main", &lease).group.active_tab_id;
    assert_eq!(active_before.as_deref(), Some(web1.as_str()));
    let revision_before = h.rev();
    let docs = vec![
        // Read-only temp copy can be dirty only in the shell's source view, but
        // Core marks it as not saveable.
        doc(&temp_tab.id, &temp_tab.path, 4, true, true),
        doc(&local1.id, &local1.path, 3, true, false),
        doc(&local2.id, &local2.path, 5, true, false),
    ];

    let prepared = h.apply(
        "main",
        &lease,
        BrowserAction::ClosePrepare {
            kind: "all".into(),
            tab_id: None,
            docs: docs.clone(),
        },
    );
    assert!(prepared.accepted, "prepare: {prepared:?}");
    let value = prepared.result.clone().unwrap();
    let operation_id = value["operationId"].as_str().unwrap().to_string();
    assert_eq!(value["kind"], "all");
    assert_eq!(value["target"], "close");
    assert_eq!(value["ownerWindow"], "main");
    assert_eq!(value["platformLeaveSupported"], true);
    assert_eq!(value["destructive"], true);
    assert_eq!(value["revision"], revision_before);
    let frozen_ids: Vec<String> = value["tabIds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap().to_string())
        .collect();
    assert_eq!(frozen_ids, before);
    assert_eq!(value["items"].as_array().unwrap().len(), 6);
    assert_eq!(value["dirty"].as_array().unwrap().len(), 3);
    let temp_dirty = value["dirty"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["tabId"] == temp_tab.id.as_str())
        .unwrap();
    assert_eq!(temp_dirty["canSave"], false);
    assert_eq!(temp_dirty["readOnly"], true);

    // During confirmation the same batch (and all other closes/transfers) is
    // blocked while unrelated actions still work.
    let busy = h.apply_err(
        "main",
        &lease,
        BrowserAction::ClosePrepare {
            kind: "all".into(),
            tab_id: None,
            docs: docs.clone(),
        },
    );
    assert_eq!(busy.code, ErrorCode::StaleOwner);
    assert_eq!(busy.detail_id.as_deref(), Some("close-busy"));
    let legacy_busy = h.apply_err(
        "main",
        &lease,
        BrowserAction::Close {
            tab_id: web1.clone(),
        },
    );
    assert_eq!(legacy_busy.detail_id.as_deref(), Some("close-busy"));
    let transfer_busy = h.apply_err(
        "main",
        &lease,
        BrowserAction::TransferPrepare {
            tab_ids: vec![web1.clone()],
            target: "detached".into(),
            docs: vec![],
        },
    );
    assert_eq!(transfer_busy.detail_id.as_deref(), Some("close-busy"));

    // Second item cancels after the first would have been saved: the whole
    // batch is abandoned with zero mutation.
    let cancelled = h.apply(
        "main",
        &lease,
        BrowserAction::CloseCommit {
            operation_id: operation_id.clone(),
            decisions: vec![
                decision(&local1.id, 3, "saved"),
                decision(&local2.id, 5, "cancelled"),
                decision(&temp_tab.id, 4, "discarded"),
            ],
            confirmed_leave: vec![],
        },
    );
    assert!(cancelled.accepted, "cancel commit: {cancelled:?}");
    let result = cancelled.result.unwrap();
    assert_eq!(result["cancelled"], true);
    assert_eq!(result["closedTabs"].as_array().unwrap().len(), 0);
    assert_eq!(h.rev(), revision_before, "cancel must not bump revision");
    assert_eq!(group_tab_ids(&h, &lease), before);
    assert_eq!(
        h.snapshot("main", &lease).group.active_tab_id,
        active_before
    );
    assert_eq!(active_local_sessions(&h), 3);
    assert!(Path::new(&temp_path).exists());
    assert!(crate::viewer::is_owned_temp(Path::new(&temp_path)));
    assert_eq!(pop_recent_closed(&h), None);
    // The cancelled guard is gone: prepare works again and close.cancel is
    // idempotent.
    let again = h.apply(
        "main",
        &lease,
        BrowserAction::ClosePrepare {
            kind: "all".into(),
            tab_id: None,
            docs,
        },
    );
    assert!(again.accepted);
    let op2 = again.result.unwrap()["operationId"]
        .as_str()
        .unwrap()
        .to_string();
    let cancelled2 = h.apply(
        "main",
        &lease,
        BrowserAction::CloseCancel {
            operation_id: op2.clone(),
        },
    );
    assert_eq!(cancelled2.result.unwrap()["already"], false);
    let cancelled3 = h.apply(
        "main",
        &lease,
        BrowserAction::CloseCancel { operation_id: op2 },
    );
    assert_eq!(cancelled3.result.unwrap()["already"], true);
    assert_eq!(group_tab_ids(&h, &lease), before);
    assert_eq!(active_local_sessions(&h), 3);
    let _ = (web1, _web2);
    crate::viewer::release_temp(&temp_path).unwrap();
}

#[test]
fn close_commit_save_success_releases_once_records_only_safe_get_and_keeps_temp() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let (temp_tab, _temp_token, temp_path) =
        open_temp_local(&h, &lease, "mail.html", "<p>mail</p>");
    let local_saved = open_local(&h, &lease, "one.html", "<p>one</p>");
    let local_clean = open_local(&h, &lease, "two.html", "<p>two</p>");
    let web_get = h.open_url(&lease, "https://example.org/get", "Get");
    let post = create_post_tab(&h, &lease, "https://example.org/post");
    let before_path = h.paths.data.join("fixtures").join("one.html");
    let saved_disk = std::fs::read(&before_path).unwrap();

    let docs = vec![
        doc(&temp_tab.id, &temp_tab.path, 1, true, true),
        doc(&local_saved.id, &local_saved.path, 2, true, false),
        doc(&local_clean.id, &local_clean.path, 0, false, false),
    ];
    let before = group_tab_ids(&h, &lease);
    let prepared = h.apply(
        "main",
        &lease,
        BrowserAction::ClosePrepare {
            kind: "all".into(),
            tab_id: None,
            docs,
        },
    );
    let op = prepared.result.unwrap()["operationId"]
        .as_str()
        .unwrap()
        .to_string();
    let committed = h.apply(
        "main",
        &lease,
        BrowserAction::CloseCommit {
            operation_id: op,
            decisions: vec![
                decision(&temp_tab.id, 1, "discarded"),
                decision(&local_saved.id, 2, "saved"),
            ],
            confirmed_leave: vec![],
        },
    );
    assert!(committed.accepted, "commit: {committed:?}");
    let result = committed.result.unwrap();
    assert_eq!(result["cancelled"], false);
    assert_eq!(result["mode"], "closed");
    let closed_ids: Vec<String> = result["closedTabs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap().to_string())
        .collect();
    assert_eq!(closed_ids, before);
    assert_eq!(result["blocked"], false);
    let snapshot = h.snapshot("main", &lease);
    assert_eq!(snapshot.group.tabs.len(), 1);
    assert_eq!(snapshot.group.tabs[0].phase, TabPhase::Blank);
    assert_eq!(
        snapshot.group.active_tab_id.as_deref(),
        Some(snapshot.group.tabs[0].id.as_str())
    );
    assert_eq!(result["activeTabId"], snapshot.group.tabs[0].id.as_str());

    // Local preview sessions are released exactly once per closed local tab.
    assert_eq!(active_local_sessions(&h), 0);
    // Temp copies are owned by their caller/owner; Core revokes the preview
    // session but never deletes the backing temp copy.
    assert!(Path::new(&temp_path).exists());
    assert!(crate::viewer::is_owned_temp(Path::new(&temp_path)));
    // Core itself never writes document bytes (the shell saved it before
    // commit); closing/discarding leaves the disk untouched.
    assert_eq!(std::fs::read(&before_path).unwrap(), saved_disk);

    // Only the committed safe-GET web tab enters recently-closed: blank and
    // POST pages are never recorded.
    assert_eq!(
        pop_recent_closed(&h),
        Some("https://example.org/get".to_string())
    );
    assert_eq!(pop_recent_closed(&h), None);

    // Once the last owner releases a temp copy, the owned temp directory goes.
    crate::viewer::release_temp(&temp_path).unwrap();
    assert!(!Path::new(&temp_path).exists());
    let _ = (local_clean, web_get, post);
}

#[test]
fn close_prepare_validates_docs_and_stale_or_invalid_commits_never_mutate() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let local = open_local(&h, &lease, "one.html", "<p>one</p>");
    let web = h.open_url(&lease, "https://example.org/one", "One");
    let before = group_tab_ids(&h, &lease);
    let revision_before = h.rev();

    // Missing / path / duplicate / read-only mismatches are rejected before
    // any guard exists.
    let missing = h.apply_err(
        "main",
        &lease,
        BrowserAction::ClosePrepare {
            kind: "all".into(),
            tab_id: None,
            docs: vec![],
        },
    );
    assert_eq!(missing.code, ErrorCode::PolicyDenied);
    assert_eq!(missing.detail_id.as_deref(), Some("close-doc-missing"));
    let bad_path = h.apply_err(
        "main",
        &lease,
        BrowserAction::ClosePrepare {
            kind: "tab".into(),
            tab_id: Some(local.id.clone()),
            docs: vec![doc(&local.id, "/wrong/path.html", 0, false, false)],
        },
    );
    assert_eq!(bad_path.detail_id.as_deref(), Some("close-doc-path"));
    let bad_length = h.apply_err(
        "main",
        &lease,
        BrowserAction::ClosePrepare {
            kind: "tab".into(),
            tab_id: Some(local.id.clone()),
            docs: vec![
                doc(&local.id, &local.path, 1, true, false),
                doc(&local.id, &local.path, 1, true, false),
            ],
        },
    );
    assert_eq!(bad_length.detail_id.as_deref(), Some("close-doc-duplicate"));
    let bad_readonly = h.apply_err(
        "main",
        &lease,
        BrowserAction::ClosePrepare {
            kind: "tab".into(),
            tab_id: Some(local.id.clone()),
            docs: vec![doc(&local.id, &local.path, 1, true, true)],
        },
    );
    assert_eq!(
        bad_readonly.detail_id.as_deref(),
        Some("close-doc-readonly")
    );

    // Prepare a dirty edit at version 7, then commit with a stale edit version:
    // rejected and guard dropped with no mutation.
    let prepared = h.apply(
        "main",
        &lease,
        BrowserAction::ClosePrepare {
            kind: "tab".into(),
            tab_id: Some(local.id.clone()),
            docs: vec![doc(&local.id, &local.path, 7, true, false)],
        },
    );
    assert!(prepared.accepted, "prepare: {prepared:?}");
    let op = prepared.result.unwrap()["operationId"]
        .as_str()
        .unwrap()
        .to_string();
    // Missing dirty decision rejected but keeps the guard alive for correction.
    let missing_decision = h.apply_err(
        "main",
        &lease,
        BrowserAction::CloseCommit {
            operation_id: op.clone(),
            decisions: vec![],
            confirmed_leave: vec![],
        },
    );
    assert_eq!(missing_decision.code, ErrorCode::PolicyDenied);
    assert_eq!(
        missing_decision.detail_id.as_deref(),
        Some("close-decision-missing")
    );
    // Unknown target decision rejected.
    let unknown_target = h.apply_err(
        "main",
        &lease,
        BrowserAction::CloseCommit {
            operation_id: op.clone(),
            decisions: vec![
                decision(&local.id, 7, "saved"),
                decision(&web, 0, "discarded"),
            ],
            confirmed_leave: vec![],
        },
    );
    assert_eq!(
        unknown_target.detail_id.as_deref(),
        Some("close-decision-target")
    );
    assert_eq!(group_tab_ids(&h, &lease), before);
    let stale = h.apply_err(
        "main",
        &lease,
        BrowserAction::CloseCommit {
            operation_id: op.clone(),
            decisions: vec![decision(&local.id, 6, "saved")],
            confirmed_leave: vec![],
        },
    );
    assert_eq!(stale.code, ErrorCode::StaleOwner);
    assert_eq!(stale.detail_id.as_deref(), Some("close-stale"));
    assert_eq!(h.rev(), revision_before);
    assert_eq!(group_tab_ids(&h, &lease), before);
    assert_eq!(active_local_sessions(&h), 1);

    // State change between prepare and commit invalidates the frozen revision.
    let prepared = h.apply(
        "main",
        &lease,
        BrowserAction::ClosePrepare {
            kind: "tab".into(),
            tab_id: Some(local.id.clone()),
            docs: vec![doc(&local.id, &local.path, 7, true, false)],
        },
    );
    let op = prepared.result.unwrap()["operationId"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        h.apply(
            "main",
            &lease,
            BrowserAction::Create {
                url: None,
                active: Some(false),
                pinned: None,
                background: None,
            },
        )
        .accepted
    );
    let changed = h.apply_err(
        "main",
        &lease,
        BrowserAction::CloseCommit {
            operation_id: op,
            decisions: vec![decision(&local.id, 7, "saved")],
            confirmed_leave: vec![],
        },
    );
    assert_eq!(changed.code, ErrorCode::StaleOwner);
    assert_eq!(changed.detail_id.as_deref(), Some("close-stale"));
    assert!(h.tab("main", &lease, &local.id).is_some());
    assert_eq!(active_local_sessions(&h), 1);
    // Guard was dropped: a fresh prepare + saved commit closes once.
    let prepared = h.apply(
        "main",
        &lease,
        BrowserAction::ClosePrepare {
            kind: "tab".into(),
            tab_id: Some(local.id.clone()),
            docs: vec![doc(&local.id, &local.path, 7, true, false)],
        },
    );
    let op = prepared.result.unwrap()["operationId"]
        .as_str()
        .unwrap()
        .to_string();
    let committed = h.apply(
        "main",
        &lease,
        BrowserAction::CloseCommit {
            operation_id: op,
            decisions: vec![decision(&local.id, 7, "saved")],
            confirmed_leave: vec![],
        },
    );
    assert_eq!(committed.result.unwrap()["mode"], "closed");
    assert!(h.tab("main", &lease, &local.id).is_none());
    assert_eq!(active_local_sessions(&h), 0);
}

#[test]
fn close_background_dirty_local_tab_is_protected_while_anchor_stays_active() {
    let h = Harness::new();
    let mount = h.open_main();
    let lease = LeaseRef::from_mount(&mount);
    let local = open_local(&h, &lease, "one.html", "<p>one</p>");
    let anchor = h.open_url(&lease, "https://example.org/anchor", "Anchor");
    let other = h.open_url(&lease, "https://example.org/other", "Other");
    assert!(
        h.apply(
            "main",
            &lease,
            BrowserAction::Select {
                tab_id: anchor.clone()
            }
        )
        .accepted
    );
    let before = group_tab_ids(&h, &lease);
    assert_eq!(before.len(), 4);
    let docs = vec![doc(&local.id, &local.path, 9, true, false)];

    // First decision: cancel the batch (background dirty tab is not rendered,
    // yet its document guard is required and honoured).
    let prepared = h.apply(
        "main",
        &lease,
        BrowserAction::ClosePrepare {
            kind: "others".into(),
            tab_id: Some(anchor.clone()),
            docs: docs.clone(),
        },
    );
    assert!(prepared.accepted, "prepare: {prepared:?}");
    let value = prepared.result.unwrap();
    let op = value["operationId"].as_str().unwrap().to_string();
    let frozen: Vec<String> = value["tabIds"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| id.as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        frozen,
        vec![before[0].clone(), local.id.clone(), other.clone()]
    );
    assert_eq!(value["dirty"][0]["tabId"], local.id.as_str());
    let cancelled = h.apply(
        "main",
        &lease,
        BrowserAction::CloseCommit {
            operation_id: op,
            decisions: vec![decision(&local.id, 9, "cancelled")],
            confirmed_leave: vec![],
        },
    );
    assert_eq!(cancelled.result.unwrap()["cancelled"], true);
    assert_eq!(group_tab_ids(&h, &lease), before);
    assert_eq!(active_local_sessions(&h), 1);

    let prepared = h.apply(
        "main",
        &lease,
        BrowserAction::ClosePrepare {
            kind: "others".into(),
            tab_id: Some(anchor.clone()),
            docs,
        },
    );
    let op = prepared.result.unwrap()["operationId"]
        .as_str()
        .unwrap()
        .to_string();
    let committed = h.apply(
        "main",
        &lease,
        BrowserAction::CloseCommit {
            operation_id: op,
            decisions: vec![decision(&local.id, 9, "saved")],
            confirmed_leave: vec![],
        },
    );
    let result = committed.result.unwrap();
    assert_eq!(result["mode"], "closed");
    assert_eq!(result["activeTabId"], anchor.as_str());
    let snapshot = h.snapshot("main", &lease);
    let ids: Vec<&str> = snapshot
        .group
        .tabs
        .iter()
        .map(|tab| tab.id.as_str())
        .collect();
    assert_eq!(ids, vec![anchor.as_str()]);
    assert_eq!(
        snapshot.group.active_tab_id.as_deref(),
        Some(anchor.as_str())
    );
    assert_eq!(active_local_sessions(&h), 0);
    // Only the closed GET page is recoverable; background local file is not.
    assert_eq!(
        pop_recent_closed(&h),
        Some("https://example.org/other".to_string())
    );
    assert_eq!(pop_recent_closed(&h), None);
}

#[test]
fn close_leave_protection_blocks_until_confirmed_or_reports_unsupported() {
    let (h, lease, mock) = main_with_mock(true);
    let web = h.open_url(&lease, "https://example.org/form", "Form");
    mock.block_leave(&web, "example.org");
    let prepared = h.apply(
        "main",
        &lease,
        BrowserAction::ClosePrepare {
            kind: "tab".into(),
            tab_id: Some(web.clone()),
            docs: vec![],
        },
    );
    let value = prepared.result.unwrap();
    let op = value["operationId"].as_str().unwrap().to_string();
    assert_eq!(value["platformLeaveSupported"], true);
    assert_eq!(value["leave"][0]["tabId"], web.as_str());
    assert_eq!(value["leave"][0]["source"], "example.org");
    assert_eq!(value["destructive"], true);

    // Without confirming the reported leave guard, commit returns a
    // structured blocked result with zero mutation and keeps the guard alive.
    let blocked = h.apply(
        "main",
        &lease,
        BrowserAction::CloseCommit {
            operation_id: op.clone(),
            decisions: vec![],
            confirmed_leave: vec![],
        },
    );
    assert!(blocked.accepted);
    let blocked_value = blocked.result.unwrap();
    assert_eq!(blocked_value["blocked"], true);
    assert_eq!(blocked_value["mode"], "leave-required");
    assert_eq!(blocked_value["leave"][0]["tabId"], web.as_str());
    assert_eq!(blocked_value["closedTabs"].as_array().unwrap().len(), 0);
    assert!(h.tab("main", &lease, &web).is_some());

    let committed = h.apply(
        "main",
        &lease,
        BrowserAction::CloseCommit {
            operation_id: op,
            decisions: vec![],
            confirmed_leave: vec![web.clone()],
        },
    );
    assert_eq!(committed.result.unwrap()["mode"], "closed");
    assert!(h.tab("main", &lease, &web).is_none());

    // A platform that cannot probe non-destructively reports the capability
    // gap plus every loaded page as an explicit confirmation target. Commit
    // without that confirmation blocks instead of treating the page as safe;
    // blank pages do not add confirmation noise.
    let web2 = h.open_url(&lease, "https://example.org/plain", "Plain");
    *mock.leave_supported.lock().unwrap() = false;
    let prepared = h.apply(
        "main",
        &lease,
        BrowserAction::ClosePrepare {
            kind: "tab".into(),
            tab_id: Some(web2.clone()),
            docs: vec![],
        },
    );
    let value = prepared.result.unwrap();
    assert_eq!(value["platformLeaveSupported"], false);
    assert_eq!(value["leaveState"], "unknown");
    assert_eq!(value["leave"].as_array().unwrap().len(), 1);
    assert_eq!(value["leave"][0]["tabId"], web2.as_str());
    assert_eq!(value["leave"][0]["source"], "https://example.org");
    let op = value["operationId"].as_str().unwrap().to_string();
    let blocked = h.apply(
        "main",
        &lease,
        BrowserAction::CloseCommit {
            operation_id: op.clone(),
            decisions: vec![],
            confirmed_leave: vec![],
        },
    );
    let blocked_value = blocked.result.unwrap();
    assert_eq!(blocked_value["blocked"], true);
    assert_eq!(blocked_value["mode"], "leave-required");
    assert_eq!(blocked_value["leaveState"], "unknown");
    assert!(h.tab("main", &lease, &web2).is_some());
    let committed = h.apply(
        "main",
        &lease,
        BrowserAction::CloseCommit {
            operation_id: op,
            decisions: vec![],
            confirmed_leave: vec![web2.clone()],
        },
    );
    assert_eq!(committed.result.unwrap()["mode"], "closed");
    assert!(h.tab("main", &lease, &web2).is_none());
    assert!(
        mock.calls()
            .iter()
            .any(|call| matches!(call, TransportCall::ProbeLeave { .. }))
    );

    // A blank New tab on an unsupported platform needs no impact prompt.
    let blank = create_blank(&h, &lease);
    let prepared = h.apply(
        "main",
        &lease,
        BrowserAction::ClosePrepare {
            kind: "tab".into(),
            tab_id: Some(blank.clone()),
            docs: vec![],
        },
    );
    let value = prepared.result.unwrap();
    assert_eq!(value["leaveState"], "allowed");
    assert!(value["leave"].as_array().unwrap().is_empty());
    let op = value["operationId"].as_str().unwrap().to_string();
    let committed = h.apply(
        "main",
        &lease,
        BrowserAction::CloseCommit {
            operation_id: op,
            decisions: vec![],
            confirmed_leave: vec![],
        },
    );
    assert_eq!(committed.result.unwrap()["mode"], "closed");
}
