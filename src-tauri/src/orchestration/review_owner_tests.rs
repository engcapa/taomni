//! Permissions for resolving and reanchoring a previous snapshot's notes.
use super::*;

#[test]
fn r2526_historical_review_is_limited_to_the_unlocked_writer_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let svc = OrchestrationService::open_persistent(dir.path(), "review-owner").unwrap();
    let observer = OrchestrationService::open_read_only(dir.path(), "review-owner").unwrap();
    for (service, label, private, advertised) in [
        (&svc, "main", true, true),
        (&svc, "detached", true, false),
        (&svc, "main", false, false),
        (&observer, "main", true, false),
    ] {
        let state = service
            .store_guard()
            .unwrap()
            .build_snapshot_for_window("review".into(), label, private)
            .unwrap();
        assert_eq!(
            state.capabilities.iter().any(|v| v == "diff.reanchor"),
            advertised
        );
        assert!(state.capabilities.iter().any(|v| v == "diff-review"));
    }
}

#[test]
fn r2527_historical_commands_cannot_be_replayed_by_an_observer_or_in_another_generation() {
    let svc = OrchestrationService::open_in_memory("review-owner").unwrap();
    let detached = AuthenticatedPrincipal::desktop_human("other", now_ms());
    let mut changed = human();
    changed.subject = "different".into();
    for (command, p) in [
        (
            "review.annotate",
            json!({"generation":"prior","reanchor":{}}),
        ),
        (
            "review.resolve",
            json!({"generation":"prior","currentSnapshotId":"old"}),
        ),
    ] {
        for actor in [&detached, &changed] {
            let r = exec(&svc, actor, "old-request", command, p.clone());
            assert_eq!(r.error.unwrap().code, ErrorCode::Unauthorized);
        }
        let r = exec(&svc, &human(), "old-request", command, p.clone());
        assert_eq!(r.error.unwrap().code, ErrorCode::PreviewStale);
        svc.on_vault_locked(now_ms()).unwrap();
        let r = exec(&svc, &human(), "old-request", command, p);
        assert_eq!(r.error.unwrap().code, ErrorCode::VaultLocked);
        svc.on_vault_unlocked();
    }
    let rows: i64 = svc
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT count(*) FROM idempotency_keys WHERE request_id='old-request'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 0);
}

#[test]
fn r2528_original_annotation_and_resolve_contracts_keep_their_own_admission() {
    for (command, params, historical) in [
        ("review.annotate", json!({"snapshotId":"same"}), false),
        ("review.resolve", json!({"snapshotId":"same"}), false),
        ("review.annotate", json!({"reanchor":null}), true),
        ("review.resolve", json!({"currentSnapshotId":null}), true),
        ("review.send", json!({"currentSnapshotId":null}), true),
        ("review.discard", json!({"reanchor":null}), true),
        ("review.resolve", json!({"reanchor":null}), true),
        ("review.annotate", json!({"currentSnapshotId":null}), true),
        ("review.send", json!({"ids":["draft"]}), false),
    ] {
        let req = OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: "test".into(),
            command: command.into(),
            params,
        };
        assert_eq!(req.requests_historical_review(), historical);
    }
}
