//! Hosted isolated NTFS only. No ordinary restore is invoked here.
use super::*;
use crate::windows_private_files::{ReplacementProgress, review_replaced_agent_member};

fn replace(root: &Path, name: &str, bytes: &[u8]) {
    write_private_atomic(&root.join(name), bytes, true).unwrap();
}

fn alter(root: &Path, name: &str, change: impl FnOnce(&mut serde_json::Value)) {
    let mut data = serde_json::from_slice(&fs::read(root.join(name)).unwrap()).unwrap();
    change(&mut data);
    replace(root, name, data.to_string().as_bytes());
}

pub(super) fn fixture(root: &Path) -> PathBuf {
    let saved = prepare(root);
    fs::remove_dir(saved.join("previous-agent")).unwrap();
    alter(root, CONTROL, |doc| doc["committed"] = json!(false));
    // Distinct primaries let the verifier distinguish the original and
    // staged bytes of both participants.
    replace(&root.join(".pending_restore/databases"), OTHER, b"second");
    alter(root, INTENT, |doc| {
        doc["manifest"]["files"][1]["sha256"] = json!(hash(b"second"))
    });
    replace(root, MAIN, b"primary");
    replace(root, OTHER, b"desktop");
    write(root, WAL, b"pending");
    saved
}

fn deny(root: &Path) {
    assert!(
        review_replaced_agent_member(root, None, |_, _, _| panic!("ineligible state")).is_err()
    );
}

fn current(root: &Path) -> (JournalReview, ReplacementProgress, Vec<u8>) {
    let mut seen = None;
    let result = review_replaced_agent_member(root, None, |plan, layout, proof| {
        seen = Some((plan.clone(), layout.clone(), proof.to_vec()));
        false
    })
    .unwrap();
    assert!(result.is_none());
    seen.unwrap()
}

fn apply(
    root: &Path,
    ordinal: u32,
    count: usize,
    removed: usize,
    token: &[u8],
) -> Option<JournalReview> {
    review_replaced_agent_member(root, Some((ID, ordinal, count, removed)), |_, _, proof| {
        proof == token
    })
    .unwrap()
    .map(|(review, _)| review)
}

#[test]
#[ignore = "Hosted Windows NTFS with private staging, a replaced primary, original WAL and real ACLs"]
fn native_replaced_member_binds_the_full_forward_layout_and_changes_only_one_original_ordinal() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let dir = tempfile::tempdir().unwrap();
    let root = &dir.path().join("profile");
    let saved = fixture(root);
    deny(root);
    let mut old = Vec::new();
    review_uncommitted_agent_member(root, None, |_, _, _, proof| {
        old = proof.to_vec();
        false
    })
    .unwrap();
    replace(root, MAIN, b"staged");
    assert!(review_uncommitted_agent_member(root, None, |_, _, _, _| panic!("preimage")).is_err());
    refuse(root);
    assert!(review_rotating_agent_member(root, None, |_, _, _| panic!("rotation")).is_err());
    assert!(review_published_agent_member(root, None, |_, _, _, _| panic!("publication")).is_err());
    assert!(inspect_restore_parents(root, || true).is_err());
    let (first, progress, ticket) = current(root);
    assert_eq!(first.remaining(), 2);
    assert_eq!(first.guarded_files, 1);
    assert_eq!(progress.replaced, ["agent"]);
    assert_eq!(progress.waiting, ["desktop"]);
    assert_eq!(progress.retained, ["agent:wal"]);
    assert!(progress.removed.is_empty());
    assert_eq!(progress.absent.len(), 5);
    assert!(apply(root, 0, 1, 0, &old).is_none());
    assert!(apply(root, 0, 2, 0, &ticket).is_none());
    assert!(apply(root, 0, 1, 1, &ticket).is_none());
    assert!(apply(root, 4, 1, 0, &ticket).is_none());
    assert!(
        review_replaced_agent_member(root, Some((EPOCH, 0, 1, 0)), |_, _, _| true)
            .unwrap()
            .is_none()
    );
    assert!(
        review_replaced_agent_member(root, Some((ID, 0, 1, 0)), |_, _, _| false)
            .unwrap()
            .is_none()
    );
    for path in [
        root.join(MAIN),
        root.join(WAL),
        root.join(OTHER),
        root.join(LOCK),
        saved.join("3"),
    ] {
        let held = std::fs::File::open(&path).unwrap();
        deny(root);
        drop(held);
    }
    replace(root, MAIN, b"staged");
    assert!(apply(root, 0, 1, 0, &ticket).is_none());
    let (_, _, next) = current(root);
    assert_ne!(ticket, next);
    fs::remove_file(root.join(WAL)).unwrap();
    assert!(apply(root, 0, 1, 0, &next).is_none());
    let (_, partial, proof) = current(root);
    assert_eq!(partial.removed, ["agent:wal"]);
    assert!(partial.retained.is_empty());
    let keys = [
        root.join(MAIN),
        root.join(OTHER),
        root.join(STATE),
        root.join(CONTROL),
        root.join(INTENT),
        saved.join("0"),
        saved.join("3"),
        saved.join("4"),
        root.join(PRIOR).join(MAIN),
        root.join(".pending_restore/databases").join(MAIN),
        root.join(".pending_restore/databases").join(OTHER),
    ];
    let snapshot = || keys.each_ref().map(|p| fs::read(p).unwrap());
    let baseline = snapshot();
    let changed = apply(root, 3, 1, 1, &proof).unwrap();
    assert_eq!(changed.remaining(), 1);
    assert!(changed.members[0].change && !changed.members[1].change);
    assert_eq!(snapshot(), baseline);
    assert!(apply(root, 0, 1, 1, &proof).is_none());
    let (_, _, stale) = current(root);
    replace(root, OTHER, b"second");
    assert!(apply(root, 0, 1, 1, &stale).is_none());
    let (_, complete, fresh) = current(root);
    assert_eq!(complete.replaced, ["agent", "desktop"]);
    assert!(complete.waiting.is_empty());
    let before = snapshot();
    assert_eq!(apply(root, 0, 2, 1, &fresh).unwrap().remaining(), 0);
    assert_eq!(current(root).0.remaining(), 0);
    assert_eq!(snapshot(), before);
    assert!(!saved.join("previous-agent").exists());
}

#[test]
#[ignore = "Hosted Windows NTFS only, unsafe origins and malformed replacement patterns must stay blocked"]
fn native_replaced_member_rejects_out_of_order_replacement_rollback_interruption_and_incomplete_originals()
 {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for cause in [
        "order",
        "early",
        "missing",
        "added",
        "rolled",
        "unknown",
        "collision",
        "generation",
        "journal",
        "intent",
        "private",
        "writable",
        "other",
        "archive",
        "rolling",
        "link",
        "folder",
        "lock",
        "staging",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let root = &dir.path().join("profile");
        let saved = fixture(root);
        replace(root, MAIN, b"staged");
        let unchanged = fs::read(saved.join("3")).unwrap();
        match cause {
            "order" => alter(root, INTENT, |d| {
                d["manifest"]["files"].as_array_mut().unwrap().reverse()
            }),
            "early" => replace(root, OTHER, b"second"),
            "missing" => fs::remove_file(root.join(MAIN)).unwrap(),
            "added" => write(root, "orchestration.db-shm", b"added"),
            "rolled" => replace(root, MAIN, b"primary"),
            "unknown" => replace(root, MAIN, b"unknown"),
            "collision" => {
                replace(&root.join(".pending_restore/databases"), OTHER, b"staged");
                alter(root, INTENT, |d| {
                    d["manifest"]["files"][1]["sha256"] = json!(hash(b"staged"))
                });
            }
            "generation" => alter(root, STATE, |d| d["generation"] = json!(ID)),
            "journal" => alter(root, CONTROL, |d| d["committed"] = json!(true)),
            "intent" => fs::remove_file(root.join(INTENT)).unwrap(),
            "private" => {
                fs::remove_file(root.join(MAIN)).unwrap();
                broad(root, MAIN, "(A;;GR;;;WD)", b"staged");
            }
            "writable" => {
                fs::remove_file(saved.join("0")).unwrap();
                broad(&saved, "0", "(A;;GW;;;WD)", b"primary");
            }
            "other" => replace(root, OTHER, b"neither"),
            "archive" => replace(&saved, "4", b"changed"),
            "rolling" => replace(&root.join(PRIOR), MAIN, b"altered"),
            "link" => fs::hard_link(root.join(MAIN), root.join("alias")).unwrap(),
            "folder" => create_sqlite_directory(&saved.join("previous-agent")).unwrap(),
            "lock" => fs::remove_file(root.join(LOCK)).unwrap(),
            "staging" => replace(&root.join(".pending_restore/databases"), OTHER, b"staled"),
            _ => unreachable!(),
        }
        deny(root);
        assert_eq!(fs::read(saved.join("3")).unwrap(), unchanged, "{cause}");
    }
}
