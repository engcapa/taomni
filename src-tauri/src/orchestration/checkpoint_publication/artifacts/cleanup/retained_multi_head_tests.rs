//! No Git command or live checkout. Pair the real retention records with
//! synthetic marker, loose object and index images.
use super::*;

fn marker(f: &Fixture) -> std::path::PathBuf {
    path(f).with_file_name("MERGE_HEAD")
}

pub(super) fn prepare(f: &mut Fixture, count: usize, auto: bool) -> Vec<String> {
    let first = replay::operation(f, "MERGE_HEAD", auto);
    create(&path(f).with_file_name("MERGE_MODE"), b"no-ff", 0o600);
    create(
        &path(f).with_file_name("ORIG_HEAD"),
        format!("{}\n", f.origin.head).as_bytes(),
        0o600,
    );
    let mut heads = vec![first];
    for i in 1..count {
        let raw = format!(
            "tree {TREE}\nauthor A <a@invalid> 0 +0000\ncommitter A <a@invalid> 0 +0000\n\nincoming {i}\n"
        );
        heads.push(add_marker_object(f, "commit", raw.as_bytes()));
    }
    fs::write(marker(f), format!("{}\n", heads.join("\n"))).unwrap();
    heads
}

fn cannot_capture(f: &Fixture) {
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
fn r1271_ordered_incoming_heads_only_publish_their_count_and_existing_unmerged_stages() {
    for (format, n, auto) in [(2, 2, false), (3, 5, true), (4, 8, false)] {
        let mut f = unsealed(format, false);
        let ids = prepare(&mut f, n, auto);
        let index = fs::read(path(&f)).unwrap();
        let prior = fs::read(marker(&f)).unwrap();
        bind(&f);
        unresolved(&mut f);
        let view = report(&f, &subscriber(&f));
        let scope = &view["indexScope"]["conflicts"];
        assert_eq!(scope.as_object().unwrap().len(), 6);
        assert_eq!(
            scope["mode"],
            if auto { "multiMergeAuto" } else { "multiMerge" }
        );
        assert_eq!(scope["heads"], n);
        assert_eq!(scope["groups"], 4);
        assert_eq!(scope["format"], format);
        assert_eq!(view["entries"].as_array().unwrap().len(), 5);
        for secret in ids.iter().chain([&f.origin.head]) {
            assert!(!view.to_string().contains(secret));
        }
        assert_eq!(fs::read(path(&f)).unwrap(), index);
        assert_eq!(fs::read(marker(&f)).unwrap(), prior);
        active(&f);
    }
}

#[test]
fn r1271_malformed_duplicate_repeated_original_and_surplus_heads_never_bind_a_publication() {
    let mut f = unsealed(2, false);
    let ids = prepare(&mut f, 2, false);
    let (a, b) = (&ids[0], &ids[1]);
    for body in [
        format!("{a}\n{a}\n"),
        format!("{a}\n{b}\n{a}\n"),
        format!("{a}\n{}\n", f.origin.head),
        format!("{a}\n{b}"),
        format!("{a}\n{b}\n\n"),
        format!("{a}\n\n{b}\n"),
        format!("{a}\r\n{b}\n"),
        format!("{a}\n{}\n", b.to_uppercase()),
        format!("{a}\n{}\n", "0".repeat(40)),
        format!("{a}\nrefs/heads/other\n"),
        format!("{a}\n{}\n", "a".repeat(40)),
        format!("{a}\n{b}\0\n"),
    ] {
        fs::write(marker(&f), body).unwrap();
        cannot_capture(&f);
    }
    let mut many = unsealed(4, false);
    prepare(&mut many, 9, false);
    cannot_capture(&many);
}

#[test]
fn r1271_reordered_or_removed_incoming_heads_invalidate_both_publication_boundaries() {
    for change in ["order", "omit", "single"] {
        let mut f = unsealed(2, false);
        let mut ids = prepare(&mut f, 3, true);
        let (mut before, _) = boundary(&f, false);
        match change {
            "order" => ids.swap(1, 2),
            "omit" => ids.truncate(2),
            _ => ids.truncate(1),
        }
        fs::write(marker(&f), format!("{}\n", ids.join("\n"))).unwrap();
        let (after, publication) = boundary(&f, true);
        assert!(!before.pair(&after, publication));
    }
}

#[test]
fn r1271_a_mixed_operation_or_one_role_shared_with_a_merge_blob_or_tree_refuses_all_heads() {
    for extra in [
        "REBASE_HEAD",
        "CHERRY_PICK_HEAD",
        "MERGE_HEAD.lock",
        "blob",
        "tree",
    ] {
        let mut f = unsealed(2, false);
        let ids = prepare(&mut f, 2, true);
        match extra {
            "blob" => fs::write(
                marker(&f),
                format!("{}\n{}\n", ids[0], hex::encode(oid(OURS))),
            )
            .unwrap(),
            "tree" => fs::write(marker(&f), format!("{}\n{TREE}\n", ids[0])).unwrap(),
            _ => create(
                &path(&f).with_file_name(extra),
                format!("{}\n", ids[0]).as_bytes(),
                0o600,
            ),
        }
        cannot_capture(&f);
    }
}

#[test]
fn r1271_a_typed_non_commit_in_the_middle_cannot_return_any_anonymous_row() {
    let mut f = unsealed(4, false);
    let mut ids = prepare(&mut f, 3, false);
    ids[1] = add_marker_object(&f, "blob", b"not a commit");
    fs::write(marker(&f), format!("{}\n", ids.join("\n"))).unwrap();
    bind(&f);
    unresolved(&mut f);
    let sub = subscriber(&f);
    let v = begin(&f, &sub);
    assert_eq!(v["status"], "inspection");
    let action = confirm("compare", &v);
    let rejected = run(&f, &sub, action.clone()).unwrap();
    assert_eq!(rejected["status"], "protected");
    assert!(rejected.get("entries").is_none());
    assert!(run(&f, &sub, action).is_err());
    active(&f);
}

#[test]
fn r1271_missing_or_reordered_head_after_review_blocks_the_complete_comparison() {
    for reorder in [false, true] {
        let mut f = unsealed(3, false);
        let mut ids = prepare(&mut f, 4, true);
        bind(&f);
        unresolved(&mut f);
        let sub = subscriber(&f);
        let draft = begin(&f, &sub);
        if reorder {
            ids.swap(1, 2);
            fs::write(marker(&f), format!("{}\n", ids.join("\n"))).unwrap();
        } else {
            let leaf = f
                .origin
                .repo
                .common
                .join("objects")
                .join(&ids[2][..2])
                .join(&ids[2][2..]);
            fs::remove_file(leaf).unwrap();
        }
        let ask = confirm("compare", &draft);
        let stopped = run(&f, &sub, ask.clone()).unwrap();
        assert_eq!(stopped["status"], "protected");
        assert!(stopped.get("entries").is_none());
        assert!(run(&f, &sub, ask).is_err());
        active(&f);
    }
}
