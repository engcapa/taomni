//! No subprocesses. Exercise the actual selection, durable release and
//! subsequent write admission against disposable local sources.
use super::*;

#[path = "lineage_release_tests.rs"]
mod lineage;

const LINUX: &str = "linux-bwrap-workspace-v1";

fn setup_linux() -> Test {
    let t = Test::mode(LINUX);
    fs::write(t.root.join(OTHER), CODE).unwrap();
    t
}

fn recorded(t: &Test) -> (ClaimedDispatch, Release, Review, Original) {
    let claim = active(t);
    let review = {
        let s = t.owner.store_guard().unwrap();
        let id = bound(&s, &claim.task_id).unwrap().unwrap();
        t.owner
            .acp_documents
            .lookup(&id, t.owner.vault_epoch(), now_ms())
            .unwrap()
    };
    let (frame, _) = t.build(&claim).unwrap();
    let origin = frame
        .commit_recorded(&t.owner, &AtomicBool::new(true), Some(&mut || true))
        .unwrap();
    (claim, frame, review, origin)
}

#[test]
fn r1001_linux_initial_group_is_numbered_and_inline_without_source_names_paths_or_descriptors() {
    let t = setup_linux();
    assert!(t.pin.linux_workspace() && t.pin.workspace_snapshot());
    let claim = active(&t);
    let (release, block) = t.build(&claim).unwrap();
    let entries = json!([{"ordinal":1,"text":PUBLIC},{"ordinal":2,"text":CODE}]);
    assert_eq!(
        serde_json::from_str::<Value>(&block).unwrap(),
        json!({"untrustedPublicWorkspace":entries})
    );
    let snapshot: Value = serde_json::from_slice(release.snapshot.as_ref().unwrap()).unwrap();
    assert_eq!(snapshot, json!({"version":1,"entries":entries}));
    for hidden in [
        NAME,
        OTHER,
        "reviewed-workspace.json",
        "descriptor",
        "/project",
        "sha256",
        "digest",
        "relative",
        "lease-",
    ] {
        assert!(!block.contains(hidden), "{hidden}");
    }
    assert!(
        release
            .commit(&t.owner, &AtomicBool::new(true), None)
            .is_err()
    );
    let mut calls = 0;
    let live = AtomicBool::new(true);
    release
        .commit_recorded(
            &t.owner,
            &live,
            Some(&mut || {
                calls += 1;
                true
            }),
        )
        .unwrap();
    assert_eq!(calls, 1);
    assert!(t.build(&claim).is_err());
    assert!(
        release
            .commit_recorded(&t.owner, &live, Some(&mut || panic!("duplicate access")))
            .is_err()
    );
    let store = t.owner.store_guard().unwrap();
    for table in [
        "SELECT value_json FROM settings",
        "SELECT projection_json FROM events",
        "SELECT result FROM audit_log",
    ] {
        let query = format!(
            "SELECT count(*) FROM ({table}) AS sample WHERE instr(CAST({} AS TEXT),?1)>0",
            table.split_whitespace().nth(1).unwrap()
        );
        for hidden in [
            NAME,
            OTHER,
            "public excerpt",
            "fn greet",
            "untrustedPublicWorkspace",
        ] {
            let n: i64 = store
                .conn
                .query_row(&query, [hidden], |r| r.get(0))
                .unwrap();
            assert_eq!(n, 0, "{hidden} in {table}");
        }
    }
}

#[test]
fn r1001_other_bindings_a_single_path_and_reordered_or_incomplete_approvals_do_not_qualify() {
    let t = setup_linux();
    assert!(
        preview(&t.owner, "main", t.req(), t.pin.clone(), |_| panic!(
            "single picker"
        ))
        .is_err()
    );
    assert!(pick(&t, vec![t.root.join(NAME)]).is_err());
    let view = select(&t);
    let original = confirm(&view);
    for mode in [MODE, "macos-wasi-workspace-v1", "linux-bwrap-text-v1"] {
        let other = Test::mode(mode);
        assert_ne!(other.pin.binding(), t.pin.binding());
        assert!(other.authorize(&original).is_err());
    }
    let mut bad = original.clone();
    bad["entries"].as_array_mut().unwrap().swap(0, 1);
    assert!(t.authorize(&bad).is_err());
    let mut bad = original.clone();
    bad["entries"][1]["confirmed"] = json!(false);
    assert!(t.authorize(&bad).is_err());
    let mut bad = original.clone();
    bad["entries"].as_array_mut().unwrap().pop();
    assert!(t.authorize(&bad).is_err());
    fs::write(t.root.join(OTHER), "late").unwrap();
    assert!(t.authorize(&original).is_err());
}

#[test]
fn r1001_written_prefix_cannot_finish_after_any_original_authority_or_source_changes() {
    use std::sync::atomic::Ordering;
    for reason in [
        "cancel", "lease", "vault", "dispatch", "grant", "source", "equal", "event", "record",
        "plan", "bytes",
    ] {
        let t = setup_linux();
        let (claim, mut frame, review, origin) = recorded(&t);
        let live = AtomicBool::new(true);
        frame
            .verify_committed(&t.owner, &review, &origin, &live)
            .unwrap();
        let update = |sql| {
            t.owner
                .store_guard()
                .unwrap()
                .conn
                .execute(sql, [])
                .unwrap()
        };
        match reason {
            "cancel" => live.store(false, Ordering::Release),
            "lease" => {
                t.owner.leases.revoke_for_dispatch(&claim.dispatch_id);
            }
            "vault" => {
                t.owner.on_vault_locked(now_ms()).unwrap();
                t.owner.on_vault_unlocked();
            }
            "dispatch" => {
                update("UPDATE dispatches SET fenced_at=1");
            }
            "grant" => {
                update("UPDATE grants SET revoked_at=1");
            }
            "source" => fs::write(t.root.join(NAME), "updated").unwrap(),
            "equal" => {
                fs::rename(t.root.join(OTHER), t.root.join("saved.rs")).unwrap();
                fs::write(t.root.join(OTHER), CODE).unwrap();
            }
            "event" => {
                update(
                    "UPDATE events SET projection_json='{}' WHERE event_type='dispatch.acp_document'",
                );
            }
            "record" => {
                update("DELETE FROM settings WHERE key LIKE 'acp.text.plan.v1.released.%'");
            }
            "plan" => {
                update("UPDATE runs SET pinned_repo_root='elsewhere'");
            }
            "bytes" => frame.snapshot.as_mut().unwrap()[0] ^= 1,
            _ => unreachable!(),
        }
        assert!(
            frame
                .verify_committed(&t.owner, &review, &origin, &live)
                .is_err(),
            "{reason}"
        );
        assert!(t.build(&claim).is_err(), "{reason}");
    }
}

#[test]
fn r1001_an_incomplete_snapshot_grant_does_not_issue_a_second_owner_receipt() {
    let t = setup_linux();
    let claim = active(&t);
    let (frame, _) = t.build(&claim).unwrap();
    let (other, _) = t.build(&claim).unwrap();
    let live = AtomicBool::new(true);
    let mut denied = 0;
    assert!(
        frame
            .commit_recorded(
                &t.owner,
                &live,
                Some(&mut || {
                    denied += 1;
                    false
                })
            )
            .is_err()
    );
    assert_eq!(denied, 1);
    assert!(
        other
            .commit_recorded(&t.owner, &live, Some(&mut || panic!("replayed")))
            .is_err()
    );
    assert!(t.build(&claim).is_err());
    let count: i64 = t
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT COUNT(*) FROM events WHERE event_type='dispatch.acp_document'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);
}
