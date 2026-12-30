//! Synthetic markers and loose-object bytes only. The paired hosted
//! scenarios separately exercise Git's own checkout and replay machinery.
use super::*;
use crate::orchestration::git_branch_read::retained::IndexGuard;
use std::os::unix::fs::symlink;

const PICK: &str = "CHERRY_PICK_HEAD";
const UNDO: &str = "REVERT_HEAD";

fn at(f: &Fixture, key: &str) -> std::path::PathBuf {
    path(f).with_file_name(key)
}

pub(super) fn operation(f: &mut Fixture, marker: &str, auto: bool) -> String {
    let source =
        format!("tree {TREE}\nauthor A <a@invalid> 0 +0000\ncommitter A <a@invalid> 0 +0000\n\n");
    let original = add_marker_object(f, "commit", format!("{source}first commit\n").as_bytes());
    let target = add_marker_object(f, "commit", format!("{source}picked commit\n").as_bytes());
    f.origin.head = original.clone();
    fs::write(
        f.origin.repo.common.join("refs/heads").join(BRANCH),
        format!("{original}\n"),
    )
    .unwrap();
    create(&at(f, marker), format!("{target}\n").as_bytes(), 0o600);
    create(&at(f, "MERGE_MSG"), b"private reason", 0o600);
    if auto {
        let mut entries = b"100644 guide.txt\0".to_vec();
        entries.extend_from_slice(&oid(BASE));
        let tree = add_marker_object(f, "tree", &entries);
        assert_eq!(tree, TREE);
        create(&at(f, "AUTO_MERGE"), format!("{tree}\n").as_bytes(), 0o600);
    }
    target
}

fn impossible(f: &Fixture) {
    assert!(
        IndexWitness::capture_for(
            &f.origin.repo.root,
            &f.origin.checkout,
            BRANCH,
            &mut || true,
            None
        )
        .is_err()
    );
}

#[test]
fn r1131_all_recorded_pick_and_revert_modes_compare_the_original_stages_without_replaying_git() {
    for (version, marker, auto, expected) in [
        (2, PICK, false, "cherryPick"),
        (3, UNDO, false, "revert"),
        (4, PICK, true, "cherryPickAuto"),
        (4, UNDO, true, "revertAuto"),
    ] {
        let mut f = unsealed(version, false);
        let target = operation(&mut f, marker, auto);
        if !auto {
            create(
                &at(&f, "ORIG_HEAD"),
                format!("{}\n", f.origin.head).as_bytes(),
                0o600,
            );
        }
        bind(&f);
        unresolved(&mut f);
        let before = f.state();
        let bytes = fs::read(path(&f)).unwrap();
        let sub = subscriber(&f);
        let reply = report(&f, &sub);
        assert_eq!(reply["indexScope"]["conflicts"]["mode"], expected);
        assert_eq!(reply["indexScope"]["conflicts"]["groups"], 4);
        for item in [marker, "MERGE_MSG", target.as_str(), "picked commit"] {
            assert!(!reply.to_string().contains(item));
        }
        assert_eq!(fs::read(at(&f, "MERGE_MSG")).unwrap(), b"private reason");
        assert_eq!(
            fs::read_to_string(at(&f, marker)).unwrap(),
            format!("{target}\n")
        );
        assert_eq!(fs::read(path(&f)).unwrap(), bytes);
        assert_eq!(f.state(), before);
        active(&f);
    }
}

#[test]
fn r1131_no_rebase_sequence_merge_or_mixed_operation_can_borrow_a_single_marker() {
    for extra in [
        UNDO,
        "MERGE_HEAD",
        "MERGE_MODE",
        "REBASE_HEAD",
        "rebase-merge",
        "rebase-apply",
        "sequencer",
        "REVERT_MSG",
        "CHERRY_PICK_HEAD.lock",
        "cherry_pick_head",
        "BISECT_HEAD",
        "MERGE_AUTOSTASH",
    ] {
        let mut f = unsealed(2, false);
        let target = operation(&mut f, PICK, false);
        if extra.eq_ignore_ascii_case(PICK) {
            fs::remove_file(at(&f, PICK)).unwrap();
        }
        create(&at(&f, extra), format!("{target}\n").as_bytes(), 0o600);
        impossible(&f);
    }
}

#[test]
fn r1131_malformed_or_unbound_target_and_inconsistent_original_head_fail_closed() {
    for reason in [
        "same",
        "zero",
        "upper",
        "truncated",
        "missing",
        "multi",
        "blob",
        "stale",
    ] {
        let mut f = unsealed(3, false);
        let target = operation(&mut f, UNDO, false);
        let file = at(&f, UNDO);
        match reason {
            "same" => fs::write(file, format!("{}\n", f.origin.head)).unwrap(),
            "zero" => fs::write(file, format!("{}\n", "0".repeat(40))).unwrap(),
            "upper" => fs::write(file, format!("{}\n", "D".repeat(40))).unwrap(),
            "truncated" => fs::write(file, target).unwrap(),
            "missing" => fs::write(file, format!("{}\n", "a".repeat(40))).unwrap(),
            "multi" => fs::write(file, format!("{target}\n{target}\n")).unwrap(),
            "blob" => fs::write(file, format!("{}\n", hex::encode(oid(THEIRS)))).unwrap(),
            "stale" => create(
                &at(&f, "ORIG_HEAD"),
                format!("{target}\n").as_bytes(),
                0o600,
            ),
            _ => unreachable!(),
        }
        impossible(&f);
    }
}

#[test]
fn r1131_no_incomplete_message_or_indirect_metadata_supplies_a_replay_proof() {
    for reason in [
        "missing",
        "empty",
        "link",
        "writable",
        "alias",
        "message-lock",
    ] {
        let mut f = unsealed(4, false);
        operation(&mut f, PICK, false);
        let message = at(&f, "MERGE_MSG");
        let head = at(&f, PICK);
        let saved = f._temp.path().join("prior");
        match reason {
            "missing" => fs::remove_file(&message).unwrap(),
            "empty" => fs::write(&message, b"").unwrap(),
            "link" => {
                fs::rename(&message, &saved).unwrap();
                symlink(saved, message).unwrap();
            }
            "writable" => private(&head, 0o622),
            "alias" => fs::hard_link(&head, &saved).unwrap(),
            "message-lock" => create(&at(&f, "MERGE_MSG.lock"), b"", 0o600),
            _ => unreachable!(),
        }
        impossible(&f);
    }
}

#[test]
fn r1131_original_publication_cannot_pair_identical_objects_under_opposite_replay_markers() {
    let mut f = unsealed(4, false);
    operation(&mut f, PICK, true);
    let (mut first, _) = boundary(&f, false);
    fs::rename(at(&f, PICK), at(&f, UNDO)).unwrap();
    let (second, publication) = boundary(&f, true);
    assert!(!first.pair(&second, publication));
}

// Replacing a marker changes the linked administration directory itself.
// Ensure even filesystems with coarse timestamps observe this change.
// The old ticket must be consumed before the later conflict check runs.
fn changed_admin(f: &Fixture, sub: &str, view: &Value) -> Value {
    let dir = path(f).parent().unwrap().to_owned();
    fs::File::open(dir)
        .unwrap()
        .set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(42))
        .unwrap();
    assert_eq!(view["status"], "inspection");
    let old = confirm("compare", view);
    let stale = crate::orchestration::checkpoint_publication::changed();
    assert_eq!(run(f, sub, old.clone()).unwrap_err(), stale);
    assert_eq!(run(f, sub, old).unwrap_err(), stale);
    active(f);
    let current = begin(f, sub);
    assert_eq!(current["status"], "inspection");
    assert_ne!(current["review"], view["review"]);
    current
}

#[test]
fn r1131_replacing_any_operation_component_after_inspection_never_returns_partial_rows() {
    for name in [PICK, "MERGE_MSG", "AUTO_MERGE", "target", "original"] {
        let mut f = unsealed(4, false);
        let target = operation(&mut f, PICK, true);
        bind(&f);
        unresolved(&mut f);
        let sub = subscriber(&f);
        let prompt = begin(&f, &sub);
        let file = if matches!(name, "target" | "original") {
            let id = if name == "target" {
                &target
            } else {
                &f.origin.head
            };
            f.origin
                .repo
                .common
                .join("objects")
                .join(&id[..2])
                .join(&id[2..])
        } else {
            at(&f, name)
        };
        let bytes = fs::read(&file).unwrap();
        fs::rename(&file, f._temp.path().join("held")).unwrap();
        create(
            &file,
            &bytes,
            if matches!(name, "target" | "original") {
                0o400
            } else {
                0o600
            },
        );
        let current = if matches!(name, "target" | "original") {
            // Changing a loose object leaves the linked admin directory
            // intact, so the original inspection reaches object validation.
            prompt
        } else {
            changed_admin(&f, &sub, &prompt)
        };
        let action = confirm("compare", &current);
        let stopped = run(&f, &sub, action.clone()).unwrap();
        assert_eq!(stopped["status"], "protected");
        assert!(stopped.get("entries").is_none());
        assert!(run(&f, &sub, action).is_err());
        active(&f);
    }
}

#[test]
fn r1131_legacy_stationary_witness_cannot_be_promoted_by_a_later_unmerged_operation() {
    let f = ready(2);
    let sub = subscriber(&f);
    let prior = begin(&f, &sub);
    create(
        &at(&f, UNDO),
        format!("{}\n", "b".repeat(40)).as_bytes(),
        0o600,
    );
    create(&at(&f, "MERGE_MSG"), b"private reason", 0o600);
    let fresh = changed_admin(&f, &sub, &prior);
    let action = confirm("compare", &fresh);
    let value = run(&f, &sub, action.clone()).unwrap();
    assert_eq!(value["status"], "protected");
    assert!(run(&f, &sub, action).is_err());
    assert!(value.get("entries").is_none());
    active(&f);
}

#[test]
fn r1131_cleanup_guard_detects_operation_metadata_even_with_an_ordinary_v2_index() {
    let f = original();
    put(&f, &index_bytes(b"original", false));
    let inspect = || IndexGuard::inspect(&f.origin.repo.root, &f.origin.checkout).unwrap();
    let before = inspect();
    assert!(!before.hold());
    for marker in [
        PICK,
        UNDO,
        "MERGE_HEAD",
        "AUTO_MERGE",
        "MERGE_MSG",
        "REBASE_HEAD",
        "cherry_pick_head",
        "REVERT_HEAD.lock",
        "BISECT_START",
    ] {
        let file = at(&f, marker);
        create(&file, b"private", 0o600);
        let after = inspect();
        assert!(after != before && after.hold(), "{marker}");
        fs::remove_file(file).unwrap();
    }
    fs::create_dir(at(&f, "sequencer")).unwrap();
    assert!(inspect().hold());
    fs::remove_dir(at(&f, "sequencer")).unwrap();
    assert!(!inspect().hold());
}
