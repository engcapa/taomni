//! S02 tri-state leave probe tests (review round 2; split from close.rs).

use super::guard_support::*;
use crate::browser::model::*;

// ── S02 tri-state leave probing (review round 2) ─────────────────────────

#[test]
fn unknown_probe_requires_explicit_confirmation_but_blank_and_lossless_paths_do_not() {
    let (h, lease, mock) = main_with_mock(true);
    let web = h.open_url(&lease, "https://example.org/form", "Form");
    mock.unknown_leave(&web, "example.org");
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
    assert_eq!(value["leaveState"], "unknown");
    assert_eq!(value["leave"].as_array().unwrap().len(), 1);
    assert_eq!(value["leave"][0]["tabId"], web.as_str());
    assert_eq!(value["leave"][0]["source"], "example.org");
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
    assert_eq!(blocked_value["leaveState"], "unknown");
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

    // Blank tabs are never treated as protected pages.
    let blank = create_blank(&h, &lease);
    mock.unknown_leave(&blank, "page");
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

    // A lossless live move to a detached window never prompts about leaving.
    let web2 = h.open_url(&lease, "https://example.org/move", "Move");
    mock.block_leave(&web2, "form.example");
    let prepared = prepare_main_transfer(&h, &lease, vec![web2.clone()], "detached", vec![]);
    let value = prepared.result.unwrap();
    assert_eq!(value["requiresReloadConfirm"], false);
    assert_eq!(value["leaveState"], "allowed");
    assert!(value["leave"].as_array().unwrap().is_empty());
    let transfer_id = value["transferId"].as_str().unwrap().to_string();
    let aborted = h.apply("main", &lease, BrowserAction::TransferAbort { transfer_id });
    assert_eq!(aborted.result.unwrap()["aborted"], true);
}

#[test]
fn navigation_after_leave_confirmation_invalidates_the_guard() {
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
    assert_eq!(value["leaveState"], "needs-confirm");
    assert_eq!(value["platformLeaveSupported"], true);
    let op = value["operationId"].as_str().unwrap().to_string();
    // The page navigates after the user confirmed: the frozen nav generation
    // no longer matches, so commit rejects stale instead of closing.
    h.drive(crate::browser::driver::DriverEvent::LoadStarted {
        tab_id: web.clone(),
        url: "https://example.org/next".into(),
        is_main_frame: true,
        method: None,
        user_gesture: true,
        is_redirect: false,
    });
    let stale = h.apply_err(
        "main",
        &lease,
        BrowserAction::CloseCommit {
            operation_id: op,
            decisions: vec![],
            confirmed_leave: vec![web.clone()],
        },
    );
    assert_eq!(stale.code, ErrorCode::StaleOwner);
    assert_eq!(stale.detail_id.as_deref(), Some("close-stale"));
    assert!(h.tab("main", &lease, &web).is_some());
    // Fresh preflight probes again and requires a new confirmation.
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
    assert_eq!(value["leaveState"], "needs-confirm");
    let op = value["operationId"].as_str().unwrap().to_string();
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
}
