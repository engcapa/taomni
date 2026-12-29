//! Host authorization and descriptor metadata. Live guest behavior and
//! signed helper teardown require the hosted macOS fixture.
use super::*;
use std::sync::atomic::AtomicBool;

const MODE: &str = "macos-wasi-workspace-v1";
const SECOND: &str = "second-source.rs";
const EXAMPLE: &str = "pub const QA: i32 = 7;";

fn setup() -> Test {
    let t = Test::mode(MODE);
    fs::write(t.root.join(SECOND), EXAMPLE).unwrap();
    t
}

fn consent(t: &Test) -> Value {
    let preview = preview_files(&t.owner, "main", t.req(), t.pin.clone(), |root| {
        Ok(Some(vec![root.join(NAME), root.join(SECOND)]))
    })
    .unwrap();
    let rows = preview["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| json!({"ordinal":item["ordinal"],"digest":item["digest"],"confirmed":true}))
        .collect::<Vec<_>>();
    json!({"review":preview["review"],"digest":preview["digest"],"confirmed":true,"entries":rows})
}

#[test]
fn r431_macos_workspace_requires_the_primary_window_original_pin_and_all_reviews() {
    let t = setup();
    assert!(t.pin.mac_workspace() && t.pin.text_only() && !t.pin.windows_workspace());
    assert!(
        preview(&t.owner, "main", t.req(), t.pin.clone(), |_| panic!(
            "inline path"
        ))
        .is_err()
    );
    assert!(
        preview_files(&t.owner, "detached", t.req(), t.pin.clone(), |_| panic!(
            "picker"
        ))
        .is_err()
    );
    for old in ["macos-wasi-text-v1", "windows-lpac-workspace-v1"] {
        let other = Test::mode(old);
        let mut req = t.req();
        req.peer_ref = other.pin.binding();
        assert!(preview_files(&t.owner, "main", req, t.pin.clone(), |_| panic!("picker")).is_err());
    }
    let decision = consent(&t);
    let mut missing = decision.clone();
    missing["entries"][1]["confirmed"] = json!(false);
    assert!(t.authorize(&missing).is_err());
    let mut wrong = decision.clone();
    wrong["entries"].as_array_mut().unwrap().reverse();
    assert!(t.authorize(&wrong).is_err());
    let mut dismiss = t.req();
    dismiss.dismiss = Some(decision["review"].as_str().unwrap().to_owned());
    let closed = preview_files(&t.owner, "main", dismiss, t.pin.clone(), |_| {
        panic!("dismiss")
    })
    .unwrap();
    assert_eq!(closed["dismissed"], true);
    assert!(t.authorize(&decision).is_err());
}

#[test]
fn r431_release_contains_only_descriptor_metadata_and_exact_bytes_once() {
    let t = setup();
    let decision = consent(&t);
    let claim = t.activate_with(decision.clone());
    let (frame, block) = t.build(&claim).unwrap();
    let snapshot = frame.snapshot.as_ref().unwrap();
    let expected = json!({"version":1,"entries":[
        {"ordinal":1,"text":PUBLIC},{"ordinal":2,"text":EXAMPLE}
    ]});
    assert_eq!(serde_json::from_slice::<Value>(snapshot).unwrap(), expected);
    let descriptor: Value = serde_json::from_str(&block).unwrap();
    assert_eq!(
        descriptor,
        json!({"untrustedReadOnlyWorkspace":{
            "version":1,"descriptor":3,"count":2,"sha256":hex::encode(Sha256::digest(snapshot.as_slice()))
        }})
    );
    for private in [
        NAME,
        SECOND,
        "worktree:read",
        decision["review"].as_str().unwrap(),
    ] {
        assert!(!block.contains(private));
        assert!(!std::str::from_utf8(snapshot).unwrap().contains(private));
    }
    assert!(!block.contains(EXAMPLE));
    let active = AtomicBool::new(true);
    let duplicate = t.build(&claim).unwrap().0;
    assert!(frame.commit(&t.owner, &active, None).is_err());
    let mut published = 0;
    frame
        .commit(
            &t.owner,
            &active,
            Some(&mut || {
                published += 1;
                true
            }),
        )
        .unwrap();
    assert_eq!(published, 1);
    assert!(
        duplicate
            .commit(&t.owner, &active, Some(&mut || panic!("repeat")))
            .is_err()
    );
    assert!(t.build(&claim).is_err());
    let raw:String=t.owner.store_guard().unwrap().conn.query_row(
        "SELECT projection_json FROM events WHERE event_type='dispatch.acp_document' AND entity_id=?1",
        [&claim.dispatch_id], |r|r.get(0)
    ).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&raw).unwrap(),
        json!({"status":"releaseAuthorized","count":2,"readOnlySnapshot":true})
    );
}

#[test]
fn r431_fenced_cancelled_changed_or_relocked_macos_release_cannot_publish() {
    for cause in ["cancel", "replacement", "lock", "lease", "dispatch"] {
        let t = setup();
        let claim = t.activate_with(consent(&t));
        let (frame, _) = t.build(&claim).unwrap();
        match cause {
            "cancel" => {}
            "replacement" => {
                let old = t.root.join(SECOND);
                fs::rename(&old, t.root.join("old-source.rs")).unwrap();
                fs::write(old, EXAMPLE).unwrap();
            }
            "lock" => {
                t.owner.on_vault_locked(now_ms()).unwrap();
                t.owner.on_vault_unlocked();
            }
            "lease" => {
                t.owner.leases.revoke_for_dispatch(&claim.dispatch_id);
            }
            "dispatch" => {
                t.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute("UPDATE dispatches SET state='stopping'", [])
                    .unwrap();
            }
            _ => unreachable!(),
        }
        assert!(
            frame
                .commit(
                    &t.owner,
                    &AtomicBool::new(cause != "cancel"),
                    Some(&mut || panic!("published"))
                )
                .is_err(),
            "{cause}"
        );
        let count: i64 = t
            .owner
            .store_guard()
            .unwrap()
            .conn
            .query_row(
                "SELECT COUNT(*) FROM events WHERE event_type='dispatch.acp_document'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 0);
    }
}

#[cfg(not(windows))]
#[test]
fn r431_vault_revocation_stops_only_live_registered_original_writers() {
    use std::sync::{Arc, atomic::Ordering};
    let t = setup();
    let stopped = Arc::new(AtomicBool::new(false));
    let (stop, mut signal) = SnapshotRevocation::pair(stopped.clone());
    let unrelated = Arc::new(AtomicBool::new(false));
    let (_not_registered, mut other) = SnapshotRevocation::pair(unrelated.clone());
    let track = || t.owner.acp_documents.track_snapshot(&Arc::downgrade(&stop));
    assert!(track());
    assert!(!track());
    t.owner.on_vault_locked(now_ms()).unwrap();
    assert!(stopped.load(Ordering::Acquire));
    assert!(signal.try_recv().is_ok());
    assert!(!unrelated.load(Ordering::Acquire));
    assert!(matches!(
        other.try_recv(),
        Err(tokio::sync::oneshot::error::TryRecvError::Empty)
    ));
    t.owner.on_vault_unlocked();
    let weak = Arc::downgrade(&stop);
    drop(stop);
    assert!(!t.owner.acp_documents.track_snapshot(&weak));
}
