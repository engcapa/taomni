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

fn peer(f: &Fixture) -> PathBuf {
    let other = f.origin.repo.common.join("worktrees/other");
    fs::create_dir(&other).unwrap();
    fs::write(other.join("gitdir"), "/offline/another/.git\n").unwrap();
    fs::write(other.join("commondir"), "../..\n").unwrap();
    fs::write(other.join("HEAD"), "ref: refs/heads/other\n").unwrap();
    other
}

#[test]
fn r526_requires_a_live_original_parent_local_device_and_exactly_one_missing_leaf() {
    let f = missing();
    let a = anchor(&f.origin);
    assert!(a.registration().is_ok());
    for id in [
        "",
        "unguarded",
        "01:4",
        "1:0",
        "4:2:1",
        &f.origin.parent,
        &f.origin.admin_id,
    ] {
        let v = Anchor {
            checkout_id: id,
            ..anchor(&f.origin)
        };
        assert!(v.registration().is_err(), "{id}");
    }
    let (dev, ino) = f.origin.object.split_once(':').unwrap();
    let other = format!("{}:{ino}", dev.parse::<u64>().unwrap().wrapping_add(1));
    assert!(
        Anchor {
            checkout_id: &other,
            ..anchor(&f.origin)
        }
        .registration()
        .is_err()
    );
    let still_here = present();
    assert_eq!(view(&still_here)["reason"], "partial");
    for (fault, reason) in [
        ("offline", "offline"),
        ("parent", "identity"),
        ("repo", "offline"),
        ("present", "identity"),
        ("alias", "identity"),
        ("file", "identity"),
        ("missingAdmin", "missing"),
        ("recreatedAdmin", "identity"),
    ] {
        let f = missing();
        let c = &f.origin.checkout;
        let local = f.origin.repo.common.join("worktrees/d-1");
        let other = f._temp.path().join("other");
        match fault {
            "offline" | "parent" => {
                fs::rename(c.parent().unwrap(), &other).unwrap();
                if fault == "parent" {
                    fs::create_dir(c.parent().unwrap()).unwrap();
                }
            }
            "repo" => fs::rename(&f.origin.repo.root, other).unwrap(),
            "present" => fs::create_dir(c).unwrap(),
            "alias" => symlink(&other, c).unwrap(),
            "file" => fs::write(c, "occupied").unwrap(),
            "missingAdmin" | "recreatedAdmin" => {
                fs::rename(&local, &other).unwrap();
                if fault == "recreatedAdmin" {
                    fs::create_dir(&local).unwrap();
                }
            }
            _ => unreachable!(),
        }
        let denied = view(&f);
        assert_eq!(denied["status"], "protected", "{fault}");
        assert_eq!(denied["reason"], reason, "{fault}");
        assert!(denied.get("checkout").is_none());
        assert!(stored(&f).is_none());
        active(&f);
    }
}

#[test]
fn r526_rejects_mismatched_reverse_links_primary_heads_locks_and_ambiguous_ref_stores() {
    for fault in [
        "primary", "reverse", "relative", "common", "branch", "head", "packed", "alias", "lock",
        "index", "hard", "link", "reftable",
    ] {
        let f = missing();
        let common = &f.origin.repo.common;
        let local = common.join("worktrees/d-1");
        let loose = common.join("refs/heads").join(BRANCH);
        let packed = format!("{} refs/heads/{BRANCH}\n", f.origin.head);
        match fault {
            "primary" => {
                fs::write(common.join("HEAD"), format!("ref: refs/heads/{BRANCH}\n")).unwrap()
            }
            "reverse" => fs::write(local.join("gitdir"), "/changed/.git\n").unwrap(),
            "relative" => fs::write(local.join("gitdir"), "../../d-1/.git\n").unwrap(),
            "common" => fs::write(local.join("commondir"), "../oops\n").unwrap(),
            "branch" => fs::write(&loose, format!("{}\n", "b".repeat(40))).unwrap(),
            "head" => fs::write(local.join("HEAD"), "ref: refs/heads/main\n").unwrap(),
            "packed" => fs::write(common.join("packed-refs"), packed.repeat(2)).unwrap(),
            "alias" => fs::write(
                common.join("packed-refs"),
                packed.replace(BRANCH, &BRANCH.to_ascii_uppercase()),
            )
            .unwrap(),
            "lock" => fs::write(common.join(format!("refs/heads/{BRANCH}.lock")), "").unwrap(),
            "index" => fs::write(local.join("index.lock"), "").unwrap(),
            "hard" => fs::hard_link(local.join("HEAD"), f._temp.path().join("duplicate")).unwrap(),
            "link" => {
                fs::remove_file(local.join("HEAD")).unwrap();
                symlink(&loose, local.join("HEAD")).unwrap();
            }
            "reftable" => fs::create_dir(common.join("reftable")).unwrap(),
            _ => unreachable!(),
        }
        let rejected = view(&f);
        assert_eq!(rejected["status"], "protected", "{fault} {rejected}");
        assert!(rejected.get("checkout").is_none());
        active(&f);
    }
}

#[test]
fn r526_unchanged_offline_peers_are_metadata_only_and_never_appear_in_any_receipt() {
    let f = missing();
    let common = &f.origin.repo.common;
    let locked = common.join("worktrees/d-1/locked");
    fs::remove_file(&locked).unwrap();
    fs::remove_file(common.join("refs/heads").join(BRANCH)).unwrap();
    fs::write(
        common.join("packed-refs"),
        format!("{} refs/heads/{BRANCH}\n", f.origin.head),
    )
    .unwrap();
    let other = peer(&f);
    let kept = record(&f);
    assert_eq!(kept["gitLocked"], false);
    assert_eq!(verify(&f)["status"], "registrationSame");
    assert!(!kept.to_string().contains("another"));
    assert!(!stored(&f).unwrap().to_string().contains("offline"));
    let old = stored(&f);
    fs::write(other.join("HEAD"), format!("{}\n", f.origin.head)).unwrap();
    let changed = verify(&f);
    assert_eq!(changed["status"], "registrationChanged");
    assert!(changed["review"].is_null());
    assert_eq!(changed["previousAtMs"], kept["recordedAtMs"]);
    assert_eq!(stored(&f), old);
    fs::rename(covered(&f), &f.origin.checkout).unwrap();
    let blocked = view(&f);
    assert_eq!(blocked["reason"], "partial");
    assert_eq!(blocked["previousAtMs"], kept["recordedAtMs"]);
    assert!(f.item().is_err());
    assert_eq!(stored(&f), old);
    active(&f);
}

#[test]
fn r526_no_ambiguous_owner_alias_or_alternate_checkout_under_the_original_parent() {
    for fault in [
        "renamed", "case", "peer", "lock", "path", "symbolic", "caseRef", "peerLink",
    ] {
        let f = missing();
        let parent = f.origin.checkout.parent().unwrap();
        let heads = f.origin.repo.common.join("refs/heads");
        let p = peer(&f);
        match fault {
            "renamed" => fs::rename(covered(&f), parent.join("moved")).unwrap(),
            "case" => fs::create_dir(parent.join("D-1")).unwrap(),
            "peer" => fs::write(p.join("HEAD"), format!("ref: refs/heads/{BRANCH}\n")).unwrap(),
            "lock" => fs::write(p.join("gitdir.lock"), "").unwrap(),
            "path" => fs::write(
                p.join("gitdir"),
                format!("{}/.git\n", f.origin.checkout.display()),
            )
            .unwrap(),
            "symbolic" => {
                fs::write(heads.join("other"), format!("ref: refs/heads/{BRANCH}\n")).unwrap()
            }
            "caseRef" => {
                let alias = heads.join("taomni/attempt/D-1");
                if alias.exists() {
                    // A case-insensitive volume may already expose the original under both spellings.
                    let temp = heads.join("taomni/attempt/temp");
                    fs::rename(heads.join(BRANCH), &temp).unwrap();
                    fs::rename(temp, alias).unwrap();
                } else {
                    fs::write(alias, format!("{}\n", f.origin.head)).unwrap();
                }
            }
            "peerLink" => fs::write(p.join("commondir"), "/other\n").unwrap(),
            _ => unreachable!(),
        }
        let first = view(&f);
        let result = if first["status"] == "registrationInspection" {
            request(&f, confirm("verify", &first)).unwrap()
        } else {
            first
        };
        assert_eq!(result["status"], "protected", "{fault} {result}");
        assert!(stored(&f).is_none());
        active(&f);
    }
}

#[test]
fn r526_peer_and_storage_changes_are_rechecked_at_the_final_publication_boundary() {
    for fault in ["peer", "path", "intent", "return", "lock", "head", "unsafe"] {
        let f = missing();
        let p = peer(&f);
        let ticket = verify(&f);
        assert_eq!(ticket["status"], "registrationReady");
        match fault{
            "peer"=>fs::write(p.join("HEAD"),format!("{}\n",f.origin.head)).unwrap(),
            "path"=>fs::write(p.join("gitdir"),"/another/tree/.git\n").unwrap(),
            "intent"=>f.set("UPDATE settings SET value_json=json_set(value_json,'$.state','removed') WHERE key LIKE 'worktree.cleanup.%'"),
            "return"=>fs::rename(covered(&f),&f.origin.checkout).unwrap(),
            "lock"=>fs::remove_file(f.origin.repo.common.join("worktrees/d-1/locked")).unwrap(),
            "head"=>fs::write(f.origin.repo.common.join("HEAD"),"ref: refs/heads/elsewhere\n").unwrap(),
            "unsafe"=>fs::write(f.origin.repo.common.join("packed-refs.lock"),"").unwrap(),
            _=>unreachable!(),
        }
        assert!(
            !request(&f, confirm("record", &ticket))
                .is_ok_and(|v| v["status"] == "registrationRecorded"),
            "{fault}"
        );
        assert!(request(&f, confirm("record", &ticket)).is_err());
        assert!(stored(&f).is_none());
    }
}

#[test]
fn r526_interrupt_limits_and_late_in_place_peer_edits_are_never_partial_evidence() {
    let f = missing();
    let other = peer(&f);
    let source = anchor(&f.origin);
    let before = source.registration().unwrap();
    assert!(matches!(
        before.verify(&source, &mut || false),
        Err(Issue::Interrupted)
    ));
    let checked = before.verify(&source, &mut || true).unwrap();
    fs::write(other.join("HEAD"), "ref: refs/heads/replaced\n").unwrap();
    assert!(checked.recheck(&source, &before).is_err());
    for i in 0..513 {
        fs::write(
            f.origin
                .checkout
                .parent()
                .unwrap()
                .join(format!("other-{i}")),
            b"",
        )
        .unwrap();
    }
    assert_eq!(verify(&f)["reason"], "limit");
    assert!(stored(&f).is_none());
}
