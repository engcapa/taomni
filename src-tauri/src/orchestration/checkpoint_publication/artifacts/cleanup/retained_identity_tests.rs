//! Identity, lock and evidence loss cannot be repaired by granting a path.
use super::*;

fn anchor(o: &Origin) -> Anchor<'_> {
    Anchor {
        repo: &o.repo.root,
        common: &o.repo.common,
        checkout: &o.checkout,
        repo_id: &o.repo.location,
        common_digest: &o.repo.identity,
        parent_id: &o.parent,
        checkout_id: &o.object,
        admin: &o.admin,
        admin_id: &o.admin_id,
        branch: &o.branch,
        head: &o.head,
    }
}

#[test]
fn r481_detects_registration_loss_ambiguous_heads_lock_files_and_recreated_directories() {
    for (fault, reason) in [
        ("offline", "offline"),
        ("gone", "missing"),
        ("partial", "partial"),
        ("alias", "identity"),
        ("replace", "identity"),
        ("admin", "identity"),
        ("index", "busy"),
        ("branchLock", "busy"),
        ("pack", "busy"),
        ("branch", "identity"),
        ("layout", "unsupported"),
        ("link", "linkage"),
        ("back", "linkage"),
        ("reverse", "linkage"),
        ("HEAD", "linkage"),
        ("primary", "conflict"),
        ("peer", "conflict"),
        ("claimed", "conflict"),
    ] {
        let f = present();
        let o = &f.origin;
        let directory = &o.checkout;
        let common = &o.repo.common;
        let admin = common.join("worktrees/d-1");
        let refs = common.join("refs/heads");
        let other = f._temp.path().join("other");
        let moved = f._temp.path().join("moved");
        let branch = format!("ref: refs/heads/{BRANCH}\n");
        match fault {
            "offline" => fs::rename(&o.repo.root, &other).unwrap(),
            "gone" | "partial" => {
                fs::rename(directory, &moved).unwrap();
                if fault == "gone" {
                    fs::rename(&admin, &other).unwrap();
                }
            }
            "alias" | "replace" => {
                fs::rename(directory, &moved).unwrap();
                if fault == "alias" {
                    symlink(&moved, directory).unwrap();
                } else {
                    fs::create_dir(directory).unwrap();
                }
            }
            "admin" => {
                fs::rename(&admin, &moved).unwrap();
                fs::create_dir(&admin).unwrap();
            }
            "index" => fs::write(admin.join("index.lock"), "").unwrap(),
            "branchLock" => fs::write(refs.join(format!("{BRANCH}.lock")), "").unwrap(),
            "pack" => fs::write(common.join("packed-refs.lock"), "").unwrap(),
            "branch" => fs::write(refs.join(BRANCH), format!("{}\n", "b".repeat(40))).unwrap(),
            "layout" => fs::create_dir(common.join("reftable")).unwrap(),
            "link" => fs::write(directory.join(".git"), "gitdir: /tmp/other\n").unwrap(),
            "back" => fs::write(admin.join("commondir"), "../..\nextra\n").unwrap(),
            "reverse" => fs::write(admin.join("gitdir"), "/tmp/other/.git\n").unwrap(),
            "HEAD" => fs::write(admin.join("HEAD"), "ref: refs/heads/other\n").unwrap(),
            "primary" => fs::write(common.join("HEAD"), &branch).unwrap(),
            "peer" | "claimed" => {
                let sibling = common.join("worktrees/sibling");
                fs::create_dir(&sibling).unwrap();
                let path = if fault == "peer" { directory } else { &other };
                let head = if fault == "claimed" {
                    &branch
                } else {
                    "ref: refs/heads/other\n"
                };
                fs::write(sibling.join("gitdir"), format!("{}/.git\n", path.display())).unwrap();
                fs::write(sibling.join("HEAD"), head).unwrap();
            }
            _ => unreachable!(),
        }
        let output = inspect(&f);
        assert_eq!(output["reason"], reason, "{fault} {output}");
        assert_eq!(output["status"], "protected");
        assert!(!output.to_string().contains("other"));
        assert!(saved(&f).is_none());
        active(&f);
    }
}

#[test]
fn r481_unlocked_packed_ref_and_distinct_offline_registration_are_preserved() {
    let f = present();
    let o = &f.origin;
    let common = &o.repo.common;
    let peer = common.join("worktrees/peer");
    fs::create_dir(&peer).unwrap();
    fs::write(peer.join("gitdir"), "/offline/other/.git\n").unwrap();
    fs::write(peer.join("HEAD"), format!("{}\n", o.head)).unwrap();
    fs::remove_file(common.join("worktrees/d-1/locked")).unwrap();
    fs::remove_file(common.join("refs/heads").join(BRANCH)).unwrap();
    let original = format!("{} refs/heads/{BRANCH}\n", o.head);
    fs::write(common.join("packed-refs"), &original).unwrap();
    let view = compare(&f);
    assert_eq!(view["gitLocked"], false);
    assert_eq!(view["status"], "matched");
    fs::write(common.join("packed-refs"), original.repeat(2)).unwrap();
    assert_eq!(inspect(&f)["reason"], "linkage");
    assert!(call(&f, confirm("keep", &view)).is_err());
    assert!(saved(&f).is_none());
    assert_eq!(
        fs::read_to_string(peer.join("gitdir")).unwrap(),
        "/offline/other/.git\n"
    );
}

#[test]
fn r481_unsafe_entries_depth_bytes_and_count_limits_have_no_partial_output() {
    for fault in ["link", "hard", "nested", "depth", "size", "count", "name"] {
        let f = present();
        let files = &f.origin.checkout;
        let external = f._temp.path().join("secret");
        fs::write(&external, "do not project").unwrap();
        let path = files.join("new-entry");
        match fault {
            "link" => symlink(&external, path).unwrap(),
            "hard" => fs::hard_link(&external, path).unwrap(),
            "nested" => fs::create_dir_all(path.join(".git")).unwrap(),
            "name" => fs::write(files.join("one\nother"), "").unwrap(),
            "depth" => fs::create_dir_all(files.join("dir/".repeat(13))).unwrap(),
            "size" => fs::File::create(path)
                .unwrap()
                .set_len(MAX_BYTES + 1)
                .unwrap(),
            "count" => {
                for i in 0..MAX_ENTRIES {
                    fs::write(files.join(format!("file-{i}")), "").unwrap();
                }
            }
            _ => unreachable!(),
        }
        let result = compare(&f);
        assert_eq!(result["status"], "protected", "{fault}");
        let reason = if matches!(fault, "depth" | "size" | "count") {
            "limit"
        } else {
            "unsafeEntry"
        };
        assert_eq!(result["reason"], reason, "{fault}");
        assert_eq!(result.as_object().unwrap().len(), 5);
        assert_eq!(fs::read_to_string(&external).unwrap(), "do not project");
        assert!(saved(&f).is_none());
        active(&f);
    }
}

#[test]
fn r481_content_disagreement_and_late_replacements_do_not_issue_a_keep_ticket() {
    let f = present();
    let o = &f.origin;
    let root = anchor(o);
    let file = o.checkout.join("guide.txt");
    let probe = root.verify(&mut || true).unwrap();
    let before = probe.sample(&o.head, &mut || true).unwrap();
    fs::rename(&file, f._temp.path().join("before")).unwrap();
    fs::write(&file, b"original").unwrap();
    assert_eq!(before.recheck(&probe).err(), Some(Issue::Identity));
    fs::write(&file, b"modified").unwrap();
    let view = compare(&f);
    assert_eq!(view["status"], "different");
    assert!(view["previousAtMs"].is_null());
    assert!(view["review"].is_null());
    assert!(
        call(
            &f,
            json!({"type":"keep","worktreeId":ID,
        "review":view["inspection"],"confirmed":true})
        )
        .is_err()
    );
    assert!(saved(&f).is_none());
    active(&f);
}

#[test]
fn r481_interruption_stops_registration_and_content_reads_then_allows_a_new_selection() {
    let f = present();
    let o = &f.origin;
    let root = anchor(o);
    assert!(matches!(
        root.verify(&mut || false),
        Err(Issue::Interrupted)
    ));
    let probe = root.verify(&mut || true).unwrap();
    let large = o.checkout.join("another");
    fs::File::create(&large)
        .unwrap()
        .set_len(1024 * 1024)
        .unwrap();
    let mut count = 0;
    assert!(matches!(
        probe.sample(&o.head, &mut || {
            count += 1;
            count < 9
        }),
        Err(Issue::Interrupted)
    ));
    assert_eq!(count, 9);
    fs::remove_file(large).unwrap();
    assert_eq!(compare(&f)["status"], "matched");
    assert!(saved(&f).is_none());
}

#[test]
fn r481_later_disappearance_does_not_turn_a_saved_baseline_into_an_absence_receipt() {
    let f = present();
    call(&f, confirm("keep", &compare(&f))).unwrap();
    let first = saved(&f);
    fs::rename(&f.origin.checkout, f._temp.path().join("stored")).unwrap();
    fs::rename(
        f.origin.repo.common.join("worktrees/d-1"),
        f._temp.path().join("admin"),
    )
    .unwrap();
    let view = inspect(&f);
    assert_eq!(view["reason"], "baselineMissing");
    assert_eq!(view.as_object().unwrap().len(), 5);
    let old = f
        .call("main", json!({"type":"inspect","worktreeId":ID}))
        .unwrap();
    assert_eq!(old["status"], "protected");
    assert_eq!(first, saved(&f));
    active(&f);
}

#[test]
fn r481_lock_drift_is_reported_even_when_the_original_files_are_unchanged() {
    let f = present();
    call(&f, confirm("keep", &compare(&f))).unwrap();
    let original = saved(&f);
    let lock = f.origin.repo.common.join("worktrees/d-1/locked");
    fs::remove_file(&lock).unwrap();
    let review = compare(&f);
    assert_eq!(review["status"], "lockChanged");
    assert_eq!(review["gitLocked"], false);
    assert!(review["review"].is_null());
    assert!(!lock.exists());
    assert_eq!(saved(&f), original);
    active(&f);
}
