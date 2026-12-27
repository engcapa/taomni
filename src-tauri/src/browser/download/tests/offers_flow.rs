//! Owner routing, transfer of pending decisions, digest hints and path safety.

use super::super::publish;
use super::support::*;
use crate::browser::download::DownloadRequest;
use crate::browser::model::{DownloadState as State, ErrorCode};
use sha2::Digest;

fn request(url: &str, name: &str) -> DownloadRequest {
    DownloadRequest {
        tab_id: "tab-1".into(),
        url: url.into(),
        method: "GET".into(),
        suggested_name: name.into(),
        size: None,
        mime: Some("application/octet-stream".into()),
        etag: None,
        last_modified: None,
        digest_sha256: None,
        transport: crate::browser::model::DownloadTransport::ManagedGet,
        final_url: Some(url.into()),
        status: Some(200),
        engine_transfer_id: None,
        route_version: None,
    }
}

#[test]
fn owners_move_with_transfer_owner_for_offers_decisions_and_tasks() {
    let harness = Harness::new();
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("owned.bin");
    std::fs::write(&target, b"old").unwrap();
    let offer = harness
        .make_offer_for("https://example.org/owned.bin", "owned.bin", "browser-1")
        .unwrap()
        .unwrap();
    assert_eq!(
        harness.manager.owner_for_offer(&offer.offer_id).as_deref(),
        Some("browser-1")
    );
    let offer_delta = harness
        .events()
        .into_iter()
        .find(|(delta, _)| {
            delta
                .offer
                .as_ref()
                .is_some_and(|o| o.offer_id == offer.offer_id)
        })
        .expect("offer delta");
    assert_eq!(offer_delta.1, "browser-1");
    assert!(harness.manager.snapshot_for_window("main").1.is_empty());
    assert_eq!(
        harness.manager.snapshot_for_window("browser-1").1,
        vec![offer.clone()]
    );
    assert!(
        harness
            .manager
            .delta_belongs_to("browser-1", &offer_delta.0)
    );

    // Offer + pending decision move together.
    let decision_id = harness
        .choose(&offer.offer_id, &target, false)
        .decision_id
        .unwrap();
    assert_eq!(
        harness.manager.owner_for_decision(&decision_id).as_deref(),
        Some("browser-1")
    );
    assert_eq!(harness.manager.snapshot_for_window("main").2.len(), 0);
    assert_eq!(harness.manager.transfer_owner("browser-1", "main"), 2);
    assert!(
        !harness
            .manager
            .delta_belongs_to("browser-1", &offer_delta.0)
    );
    assert!(harness.manager.delta_belongs_to("main", &offer_delta.0));
    assert_eq!(harness.manager.snapshot_for_window("main").2.len(), 1);
    assert!(
        harness
            .manager
            .snapshot_for_window("browser-1")
            .1
            .is_empty()
    );
    assert_eq!(
        harness.manager.owner_for_offer(&offer.offer_id).as_deref(),
        Some("main")
    );
    assert_eq!(
        harness.manager.owner_for_decision(&decision_id).as_deref(),
        Some("main")
    );
    assert_eq!(harness.manager.transfer_owner("browser-1", "main"), 0);
    // Moving a prompt also moves its exclusive reservation. Only the
    // transferred owner's cancellation frees that path for a different offer.
    harness.manager.answer(&decision_id, "cancel").unwrap();
    assert!(harness.manager.snapshot_for_window("main").2.is_empty());

    harness.clear_events();
    let body = body_of(800);
    let server = TestServer::start(body.clone());
    // Changing the URL keeps the same target/offer; use the current server so
    // the overwrite answer can actually download.
    let offer = harness
        .make_offer_for(&server.url("/owned.bin"), "owned.bin", "browser-2")
        .unwrap()
        .unwrap();
    let decision_id = harness
        .choose(&offer.offer_id, &target, false)
        .decision_id
        .unwrap();
    let outcome = harness
        .manager
        .answer_with_outcome(&decision_id, "overwrite")
        .unwrap();
    let task_id = outcome.task_id.unwrap();
    assert_eq!(
        harness.manager.owner_for_task(&task_id).as_deref(),
        Some("browser-2")
    );
    let task = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(task.id, task_id);
    assert!(harness.manager.snapshot_for_window("main").0.is_empty());
    assert_eq!(
        harness.manager.snapshot_for_window("browser-2").0[0].id,
        task_id
    );
    // Every delta after the move went to browser-2.
    harness.clear_events();
    assert_eq!(harness.manager.transfer_owner("browser-2", "browser-9"), 1);
    assert_eq!(
        harness.manager.owner_for_task(&task_id).as_deref(),
        Some("browser-9")
    );
    assert_eq!(std::fs::read(&target).unwrap(), body);
    harness.manager.cancel(&task_id).unwrap_err(); // completed cannot be cancelled
    harness.manager.remove_record(&task_id).unwrap();
    let removal = harness
        .events()
        .into_iter()
        .find(|(delta, _)| delta.removed_task_id.as_deref() == Some(task_id.as_str()))
        .expect("removal delta");
    assert_eq!(removal.1, "browser-9");
    assert!(
        target.exists(),
        "removeRecord never deletes the published file"
    );
}

#[test]
fn driver_digest_hint_verifies_and_bad_hint_is_not_guessed() {
    let body = body_of(1024);
    let digest = sha256_hex(&body);
    let b64 = base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        sha2::Sha256::digest(&body),
    );
    let server = TestServer::start(body.clone());
    let dir = tempfile::tempdir().unwrap();
    let harness = Harness::new();
    let mut req = request(&server.url("/hint.bin"), "hint.bin");
    req.digest_sha256 = Some(b64);
    let offer = harness.manager.create_offer(req, "main").unwrap().unwrap();
    let task_id = harness
        .choose(&offer.offer_id, &dir.path().join("hint.bin"), false)
        .task_id
        .unwrap();
    let task = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(task.expected_sha256.as_deref(), Some(digest.as_str()));
    assert_eq!(task.actual_sha256.as_deref(), Some(digest.as_str()));
    assert_eq!(task.checksum_kind.as_deref(), Some("sha-256"));

    // An unparseable hint is ignored rather than guessed: no expected digest.
    let mut req = request(&server.url("/hint.bin"), "hint2.bin");
    req.digest_sha256 = Some("not-a-real-digest".into());
    let offer = harness.manager.create_offer(req, "main").unwrap().unwrap();
    let task_id = harness
        .choose(&offer.offer_id, &dir.path().join("hint2.bin"), false)
        .task_id
        .unwrap();
    let task = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    assert_eq!(task.expected_sha256, None);
    assert_eq!(task.checksum_kind.as_deref(), Some("none"));
    assert_eq!(task.actual_sha256.as_deref(), Some(digest.as_str()));
}

#[test]
fn choose_rejects_relative_traversal_missing_parent_and_symlink_targets() {
    let harness = Harness::new();
    let dir = tempfile::tempdir().unwrap();
    let offer = harness.make_offer(&format!("https://example.org/file.bin"), "file.bin");
    let cases = [
        (
            "relative.bin".to_owned(),
            ErrorCode::PolicyDenied,
            "target-relative",
        ),
        (
            format!("{}/../escape.bin", dir.path().display()),
            ErrorCode::PolicyDenied,
            "target-traversal",
        ),
        (
            dir.path()
                .join("missing")
                .join("x.bin")
                .display()
                .to_string(),
            ErrorCode::StorageFailed,
            "target-parent-missing",
        ),
        (
            dir.path().display().to_string(),
            ErrorCode::PolicyDenied,
            "target-invalid",
        ),
    ];
    for (path, code, detail) in cases {
        let error = harness
            .manager
            .choose(&offer.offer_id, Some(&path), false)
            .unwrap_err();
        assert_eq!(error.code, code, "path {path}");
        assert_eq!(error.detail_id.as_deref(), Some(detail), "path {path}");
    }
    // The offer survives failed choices and can still be used.
    assert_eq!(harness.manager.snapshot().1.len(), 1);
    assert!(harness.manager.snapshot().0.is_empty());
    assert!(
        harness
            .events()
            .iter()
            .all(|(delta, _)| delta.task.is_none())
    );

    #[cfg(unix)]
    {
        let victim = dir.path().join("victim.txt");
        std::fs::write(&victim, b"victim").unwrap();
        let link = dir.path().join("link.bin");
        std::os::unix::fs::symlink(&victim, &link).unwrap();
        let error = harness
            .manager
            .choose(&offer.offer_id, Some(link.to_str().unwrap()), false)
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::PolicyDenied);
        assert_eq!(error.detail_id.as_deref(), Some("target-symlink"));
        assert_eq!(std::fs::read(&victim).unwrap(), b"victim");
    }
}

#[cfg(unix)]
#[test]
fn symlinked_parent_is_resolved_and_task_stores_canonical_target() {
    use std::os::unix::fs::symlink;
    let body = body_of(600);
    let server = TestServer::start(body.clone());
    let real = tempfile::tempdir().unwrap();
    let link_root = tempfile::tempdir().unwrap();
    let link_dir = link_root.path().join("alias");
    symlink(real.path(), &link_dir).unwrap();
    let harness = Harness::new();
    let offer = harness.make_offer(&server.url("/canon.bin"), "canon.bin");
    let target_via_link = link_dir.join("canon.bin");
    let outcome = harness.choose(&offer.offer_id, &target_via_link, false);
    let task_id = outcome.task_id.unwrap();
    let task = harness.wait_for_sync(&task_id, WAIT, |task| task.state == State::Completed);
    let canonical_dir = real.path().canonicalize().unwrap();
    let expected = canonical_dir.join("canon.bin");
    assert_eq!(
        task.target_path.as_deref(),
        Some(expected.to_string_lossy().as_ref())
    );
    assert_eq!(std::fs::read(&expected).unwrap(), body);
    // The parent alias resolves to the same directory and is left intact; the
    // target itself is a regular file in the real directory.
    assert!(
        std::fs::symlink_metadata(&link_dir)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert!(
        std::fs::symlink_metadata(&target_via_link)
            .unwrap()
            .is_file()
    );
    let partial = publish::partial_path_for(&canonical_dir, &task_id);
    assert!(!partial.exists());
}

#[test]
fn unknown_decision_and_unknown_task_errors_are_not_found() {
    let harness = Harness::new();
    let error = harness
        .manager
        .answer("missing-decision", "cancel")
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    assert_eq!(error.detail_id.as_deref(), Some("decision-not-found"));
    let error = harness.manager.pause("missing-task").unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    let error = harness.manager.resume("missing-task").unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    let error = harness.manager.cancel("missing-task").unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    let error = harness.manager.retry("missing-task").unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    let error = harness.manager.cleanup("missing-task").unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    let error = harness.manager.remove_record("missing-task").unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    assert!(harness.manager.owner_for_offer("nope").is_none());
    assert!(harness.manager.owner_for_task("nope").is_none());
    assert!(harness.manager.owner_for_decision("nope").is_none());
}

#[test]
fn clear_records_drops_terminal_tasks_and_offers_but_keeps_in_flight() {
    let body = body_of(3000);
    let server = TestServer::start(body.clone());
    let dir = tempfile::tempdir().unwrap();
    let harness = Harness::new();

    // Completed task.
    let (completed_id, completed_target) =
        harness.start(&server.url("/done.bin"), dir.path(), "done.bin");
    let _ = harness.wait_for_sync(&completed_id, WAIT, |task| task.state == State::Completed);
    // Failed task (404).
    server.script(vec![Reply::fixed(404)]);
    let (failed_id, _) = harness.start(&server.url("/missing.bin"), dir.path(), "missing.bin");
    let _ = harness.wait_for_sync(&failed_id, WAIT, |task| task.state == State::Failed);
    // Paused in-flight task (kept).
    // Keep the stream open beyond WAIT even when the test thread is
    // descheduled. Pausing still interrupts the actual network transfer.
    let slow_body = body_of(4096 * 256);
    let slow_server = TestServer::start(slow_body);
    slow_server.set_default(Reply::resource_with(ResourceOptions {
        chunk_size: 4096,
        chunk_delay_ms: 50,
        ..Default::default()
    }));
    let (paused_id, paused_target) =
        harness.start(&slow_server.url("/slow.bin"), dir.path(), "slow.bin");
    let _ = harness.wait_for_sync(&paused_id, WAIT, |task| {
        task.state == State::Downloading && task.received_bytes >= 4096
    });
    harness.manager.pause(&paused_id).unwrap();
    // Pending offer + decision.
    let existing = dir.path().join("existing.bin");
    std::fs::write(&existing, b"keep-me").unwrap();
    let offer = harness.make_offer(&server.url("/pending.bin"), "pending.bin");
    let decision_id = harness
        .choose(&offer.offer_id, &existing, false)
        .decision_id
        .unwrap();
    harness.clear_events();

    let removed = harness.manager.clear_records().unwrap();
    assert_eq!(removed, 2, "completed + failed terminal records");
    let (tasks, offers, decisions) = harness.manager.snapshot();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].id, paused_id);
    assert!(offers.is_empty() && decisions.is_empty());
    assert_eq!(harness.removed_task_ids().len(), 2);
    assert!(harness.removed_offer_ids().contains(&offer.offer_id));
    assert!(
        harness
            .events()
            .iter()
            .any(|(delta, _)| delta.removed_decision_id.as_deref() == Some(decision_id.as_str()))
    );
    assert!(completed_target.exists());
    assert!(!paused_target.exists());
    // The paused task is still journaled and can be cancelled after cleanup.
    let slow_server_done = harness.task(&paused_id).unwrap();
    assert_eq!(slow_server_done.state, State::Paused);
    let journal = crate::browser::download::journal::Journal::new(&harness.paths);
    match journal.load(&harness.paths) {
        crate::browser::download::journal::LoadOutcome::Loaded(entries) => {
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].id, paused_id);
        }
        _ => panic!("expected persisted paused task"),
    }
    harness.manager.cancel(&paused_id).unwrap();
    assert_eq!(harness.task(&paused_id).unwrap().state, State::Cancelled);
}
