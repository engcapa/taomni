//! Exercise the real admission and write guards without running a guest.
use super::*;

fn nested(mode: &str) -> (Test, Value) {
    let t = Test::mode(mode);
    let folder = t.root.join("public/src");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join(OTHER);
    fs::write(&path, CODE).unwrap();
    let review = pick(&t, vec![t.root.join(NAME), path]).unwrap();
    assert_eq!(review["entries"][1]["relative"], "public/src/source.rs");
    let rendered = review.to_string();
    for field in ["rootId", "lineage", "inode", "changeTime"] {
        assert!(!rendered.contains(field));
    }
    (t, confirm(&review))
}

fn replace_ancestor(t: &Test) {
    fs::rename(t.root.join("public"), t.root.join("retired")).unwrap();
    fs::create_dir(t.root.join("public")).unwrap();
    fs::rename(t.root.join("retired/src"), t.root.join("public/src")).unwrap();
    assert_eq!(
        fs::read_to_string(t.root.join("public/src/source.rs")).unwrap(),
        CODE
    );
}

const MODES: [&str; 3] = [
    "windows-lpac-workspace-v1",
    "macos-wasi-workspace-v1",
    LINUX,
];

#[test]
fn r1431_all_three_offline_modes_refuse_a_stale_selection_before_approval() {
    for mode in MODES {
        let (t, op) = nested(mode);
        replace_ancestor(&t);
        assert!(t.authorize(&op).is_err(), "{mode}");
    }
}

#[test]
fn r1431_replacing_an_intermediate_directory_invalidates_a_queued_workspace_before_publication() {
    for mode in MODES {
        let (t, decision) = nested(mode);
        let claim = t.activate_with(decision);
        let (frame, _) = t.build(&claim).unwrap();
        replace_ancestor(&t);
        assert!(
            before_start(
                &t.owner,
                t.owner.vault_epoch(),
                &t.pin,
                &t.run,
                &t.task,
                &claim.dispatch_id
            )
            .is_err(),
            "{mode}"
        );
        assert!(
            frame
                .commit(
                    &t.owner,
                    &AtomicBool::new(true),
                    Some(&mut || panic!("unapproved directory"))
                )
                .is_err(),
            "{mode}"
        );
    }
}

#[test]
fn r1431_a_partial_linux_release_never_finishes_after_ancestor_replacement() {
    let (t, decision) = nested(LINUX);
    let claim = t.activate_with(decision);
    let review = {
        let s = t.owner.store_guard().unwrap();
        let id = bound(&s, &claim.task_id).unwrap().unwrap();
        t.owner
            .acp_documents
            .lookup(&id, t.owner.vault_epoch(), now_ms())
            .unwrap()
    };
    let (frame, block) = t.build(&claim).unwrap();
    assert!(!block.contains("public/src"));
    let live = AtomicBool::new(true);
    let origin = frame
        .commit_recorded(&t.owner, &live, Some(&mut || true))
        .unwrap();
    frame
        .verify_committed(&t.owner, &review, &origin, &live)
        .unwrap();
    replace_ancestor(&t);
    assert!(
        frame
            .verify_committed(&t.owner, &review, &origin, &live)
            .is_err()
    );
}
