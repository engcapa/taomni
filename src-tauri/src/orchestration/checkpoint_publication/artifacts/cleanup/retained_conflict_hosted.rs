//! Hosted Linux only. Git generates all conflict entries in an isolated
//! repository. Dispatch settlement and process exit are supplied by the
//! fixture. These cases cannot attest to a real worker or desktop dialog.
use super::*;
use crate::orchestration::{
    actor_io::ProcessExitProof, adapters::LivenessState, worktree_mgr::ProvisionedWorktree,
};

fn publish(version: u8, merge: bool) {
    exercise(version, merge, false);
}

fn exercise(version: u8, merge: bool, public: bool) {
    exercise_mode(version, merge, public, false);
}

fn exercise_mode(version: u8, merge: bool, public: bool, reconcile: bool) {
    fixture(version, merge, public, reconcile, None);
}

#[derive(Clone, Copy)]
enum Replay {
    Pick,
    Undo,
}
impl Replay {
    fn name(self) -> &'static str {
        match self {
            Self::Pick => "CHERRY_PICK_HEAD",
            Self::Undo => "REVERT_HEAD",
        }
    }
    fn mode(self, auto: bool) -> &'static str {
        match (self, auto) {
            (Self::Pick, false) => "cherryPick",
            (Self::Pick, true) => "cherryPickAuto",
            (Self::Undo, false) => "revert",
            (Self::Undo, true) => "revertAuto",
        }
    }
}

fn fixture(version: u8, merge: bool, public: bool, reconcile: bool, replay: Option<Replay>) {
    exercise_merge(version, merge, public, reconcile, replay, false);
}

fn exercise_merge(
    version: u8,
    merge: bool,
    public: bool,
    reconcile: bool,
    replay: Option<Replay>,
    multiple: bool,
) {
    assert!(!merge || replay.is_none());
    assert!(!multiple || merge);
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    let root = base.join("repo");
    let profile = base.join("profile");
    crate::orchestration::store::snapshot::Directory::create(&profile).unwrap();
    fs::create_dir(&root).unwrap();
    let git = |args: &[&str]| WorktreeManager::run_safe_git(&root, args).unwrap();
    git(&["init", "-q", "-b", "main"]);
    git(&[
        "config",
        "index.version",
        if version == 4 { "4" } else { "2" },
    ]);
    git(&["config", "merge.renames", "false"]);
    git(&["config", "rerere.enabled", "false"]);
    git(&["config", "user.name", "QA"]);
    git(&["config", "user.email", "qa@example.invalid"]);
    git(&["config", "commit.gpgsign", "false"]);
    let commit = |title: &str| {
        git(&["add", "-A"]);
        git(&["commit", "-qm", title]);
        git(&["rev-parse", "HEAD"])
    };
    let guide = if public {
        "guide.public.txt"
    } else {
        "guide.txt"
    };
    for name in [guide, "left.txt", "ordinary.txt", "right.txt"] {
        let original = if public && name == guide {
            "original guidance\n".to_owned()
        } else {
            format!("original {name}\n")
        };
        fs::write(root.join(name), original).unwrap();
    }
    let start = commit("common");
    let extra = multiple.then(|| {
        // Keep the first merge clean. An octopus can leave conflicts in
        // its final input but refuses a conflict before the last input.
        git(&["checkout", "-qb", "independent"]);
        fs::write(root.join("ordinary.txt"), "independent change\n").unwrap();
        let id = commit("independent");
        git(&["checkout", "-q", "main"]);
        id
    });
    git(&["checkout", "-qb", "other"]);
    fs::write(root.join("add.txt"), "other addition\n").unwrap();
    fs::write(root.join(guide), "other guide\n").unwrap();
    fs::write(root.join("left.txt"), "other retained\n").unwrap();
    fs::remove_file(root.join("right.txt")).unwrap();
    let other = commit("other");
    let other = if matches!(replay, Some(Replay::Undo)) {
        // Undoing the inverse commit has the same base and input tree as
        // the cherry-pick. Both must preserve all four conflict groups.
        git(&["read-tree", "--reset", "-u", &start]);
        commit("undo the other side")
    } else {
        other
    };
    git(&["checkout", "-q", "main"]);
    fs::write(root.join("add.txt"), "local addition\n").unwrap();
    fs::write(root.join(guide), "local guide\n").unwrap();
    fs::remove_file(root.join("left.txt")).unwrap();
    fs::write(root.join("right.txt"), "local retained\n").unwrap();
    let head = commit("main side");

    let service = OrchestrationService::open_persistent(&profile, "g").unwrap();
    let (run_id, checkout, _) = seed(&service, &root, &base.join("working"), &head);
    git(&[
        "worktree",
        "add",
        "-q",
        "-b",
        BRANCH,
        checkout.to_str().unwrap(),
        "HEAD",
    ]);
    service
        .store_guard()
        .unwrap()
        .conn
        .execute("DELETE FROM settings WHERE key=?1", [MARKER])
        .unwrap();
    let linked = |args: &[&str]| WorktreeManager::run_safe_git(&checkout, args).unwrap();
    let common = root.join(".git");
    let admin = common.join("worktrees/d-1");
    let index = admin.join("index");
    if let Some(kind) = replay {
        let outcome = match kind {
            Replay::Pick => WorktreeManager::run_safe_git(&checkout, &["cherry-pick", &other]),
            Replay::Undo => {
                WorktreeManager::run_safe_git(&checkout, &["revert", "--no-edit", &other])
            }
        };
        assert!(outcome.is_err());
        assert_eq!(
            fs::read_to_string(admin.join(kind.name())).unwrap(),
            format!("{other}\n")
        );
        assert_eq!(linked(&["rev-parse", "HEAD"]), head);
        assert!(admin.join("MERGE_MSG").is_file());
        assert!(!admin.join("sequencer").exists());
        assert!(!admin.join("MERGE_HEAD").exists());
    } else if let Some(first) = &extra {
        multi::start(&checkout, &admin, first, &other, &head);
    } else if merge {
        assert!(
            WorktreeManager::run_safe_git(&checkout, &["merge", "--no-commit", "--no-ff", "other"])
                .is_err()
        );
        assert_eq!(
            fs::read_to_string(admin.join("MERGE_HEAD")).unwrap(),
            format!("{other}\n")
        );
        assert_eq!(
            fs::read_to_string(admin.join("ORIG_HEAD")).unwrap(),
            format!("{head}\n")
        );
    } else {
        linked(&["read-tree", "-m", &start, &head, &other]);
        assert!(!admin.join("MERGE_HEAD").exists());
    }
    if version == 3 {
        linked(&["update-index", "--skip-worktree", "--", "ordinary.txt"]);
    }
    if version == 4 {
        linked(&["update-index", "--index-version", "4"]);
    }
    // Keep the published disk file distinct from each unresolved stage.
    // A Git implementation that refreshes an existing loose object's
    // timestamps during publication cannot supply unchanged evidence.
    for name in ["add.txt", guide] {
        fs::write(checkout.join(name), format!("independent disk {name}\n")).unwrap();
    }
    for name in ["left.txt", "right.txt"] {
        let file = checkout.join(name);
        if file.exists() {
            fs::remove_file(file).unwrap();
        }
    }
    let stages = linked(&["ls-files", "--unmerged"]);
    assert_eq!(
        stages.lines().count(),
        9,
        "expected AA, UU, DU and UD stages"
    );
    let status = WorktreeManager::run_safe_git_bytes(
        &checkout,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
    )
    .unwrap();
    for expected in [
        "AA add.txt",
        &format!("UU {guide}"),
        "DU left.txt",
        "UD right.txt",
    ] {
        assert!(
            status
                .split(|b| *b == 0)
                .any(|line| line == expected.as_bytes()),
            "{expected}"
        );
    }
    let immutable = linked(&["rev-parse", &format!(":3:{guide}")]);
    let object = common
        .join("objects")
        .join(&immutable[..2])
        .join(&immutable[2..]);
    let before_object = fs::read(&object).unwrap();

    private_root(&base, &common);
    for directory in [
        &checkout,
        &common.join("objects"),
        &common.join("objects/info"),
    ] {
        assert!(directory.starts_with(&base) && directory.symlink_metadata().unwrap().is_dir());
        private(directory, 0o700);
    }
    for item in fs::read_dir(common.join("objects")).unwrap() {
        let dir = item.unwrap().path();
        if dir.file_name().unwrap().len() != 2 {
            continue;
        }
        assert!(dir.starts_with(&base) && dir.symlink_metadata().unwrap().is_dir());
        private(&dir, 0o700);
        for file in fs::read_dir(&dir).unwrap() {
            let file = file.unwrap().path();
            assert!(file.symlink_metadata().unwrap().is_file());
            private(&file, 0o400);
        }
    }
    for name in [guide, "add.txt", "ordinary.txt"] {
        private(&checkout.join(name), 0o600);
    }
    for name in [
        "index",
        "MERGE_HEAD",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "ORIG_HEAD",
        "MERGE_MSG",
        "MERGE_MODE",
        "AUTO_MERGE",
    ] {
        let file = admin.join(name);
        if file.exists() {
            assert!(file.symlink_metadata().unwrap().is_file());
            private(&file, 0o600);
        }
    }
    let before = fs::read(&index).unwrap();
    assert_eq!(&before[..8], &[b'D', b'I', b'R', b'C', 0, 0, 0, version]);
    let remote = fs::read(common.join("index")).unwrap();
    let wt = ProvisionedWorktree {
        worktree_id: ID.into(),
        repo_root: root.clone(),
        worktree_path: checkout.clone(),
        base_commit: head,
        branch: BRANCH.into(),
        setup_config: None,
        copied_ignored: vec![],
    };
    let manager = WorktreeManager::default();
    // The fixture's dispatch was settled at 4 and the run archived at 7.
    let published = manager
        .preserve_attempt_artifacts(&service, &wt, "T-1", "d-1", 4)
        .unwrap();
    assert!(published.fully_preserved && published.dirty_preserved);
    assert_eq!(published.artifact_ref, REFERENCE);
    let inventory = git(&["count-objects", "-v"]);
    let exit = ProcessExitProof {
        confirmed_exited: true,
        liveness: LivenessState::ExitedReclaimed,
        exit_code: Some(0),
        pid: None,
    };
    assert!(manager.safe_cleanup(&service, ID, &exit).is_err());
    let (raw, origin) = {
        let s = service.store_guard().unwrap();
        let value = read(&s, MARKER).unwrap().unwrap();
        assert_eq!(value["state"], "pending");
        assert_eq!(value["stageHold"], "unresolved");
        let raw = value.to_string();
        let binding = origin::load(&s, ID, &raw).unwrap();
        assert!(binding.verified_at_ms.is_none());
        let proof = ledger::load(&s, &Entry::retained(&s, ID).unwrap())
            .unwrap()
            .unwrap();
        assert!(proof.conflicted());
        assert!(proof.recovery_slot().is_none());
        (raw, binding.origin)
    };
    drop(service);
    let f = Fixture {
        _temp: tmp,
        owner: OrchestrationService::open_persistent(&profile, "g").unwrap(),
        run: run_id,
        origin,
        raw,
    };
    let f = if public && reconcile {
        copies::hosted_copies(f, true)
    } else if public {
        copies::hosted_recovery(f)
    } else {
        f
    };
    let sub = subscriber(&f);
    let view = report(&f, &sub);
    let scope = &view["indexScope"]["conflicts"];
    assert_eq!(scope["format"], version);
    assert_eq!(scope["groups"], 4);
    assert_eq!(scope["records"], 10);
    assert_eq!(
        scope["mode"],
        if let Some(kind) = replay {
            kind.mode(admin.join("AUTO_MERGE").exists())
        } else if multiple {
            assert_eq!(scope["heads"], 2);
            if admin.join("AUTO_MERGE").exists() {
                "multiMergeAuto"
            } else {
                "multiMerge"
            }
        } else if !merge {
            "index"
        } else if admin.join("AUTO_MERGE").exists() {
            "autoMerge"
        } else {
            "merge"
        }
    );
    assert_eq!(view["entries"][0]["base"], "absent");
    assert_eq!(view["entries"][1]["ours"], "contentOnly");
    assert_eq!(view["entries"][2]["base"], "indexOnly");
    assert_eq!(view["entries"][2]["ours"], "absent");
    assert_eq!(
        view["entries"][3]["role"],
        if version == 3 { "skipped" } else { "ordinary" }
    );
    assert_eq!(view["entries"][4]["theirs"], "absent");
    assert_eq!(fs::read(&index).unwrap(), before);
    assert_eq!(linked(&["ls-files", "--unmerged"]), stages);
    assert_eq!(fs::read(&object).unwrap(), before_object);
    assert_eq!(fs::read(common.join("index")).unwrap(), remote);
    assert_eq!(git(&["count-objects", "-v"]), inventory);
    assert_eq!(git(&["rev-parse", REFERENCE]), published.tree_oid);
    assert_eq!(
        fs::read(checkout.join(guide)).unwrap(),
        format!("independent disk {guide}\n").as_bytes()
    );
    assert!(manager.safe_cleanup(&f.owner, ID, &exit).is_err());
    active(&f);

    let request = begin(&f, &sub);
    let replace = if let Some(kind) = replay {
        let marker = admin.join(kind.name());
        assert_eq!(fs::read_to_string(&marker).unwrap(), format!("{other}\n"));
        assert_eq!(linked(&["rev-parse", "HEAD"]), wt.base_commit);
        marker
    } else if merge {
        let marker = admin.join("MERGE_HEAD");
        if let Some(first) = &extra {
            assert_eq!(
                fs::read_to_string(&marker).unwrap(),
                format!("{first}\n{other}\n")
            );
            assert_eq!(linked(&["rev-parse", "HEAD"]), wt.base_commit);
        }
        marker
    } else {
        object
    };
    let bytes = fs::read(&replace).unwrap();
    fs::rename(&replace, base.join("prior-object")).unwrap();
    create(
        &replace,
        &bytes,
        if merge || replay.is_some() {
            0o600
        } else {
            0o400
        },
    );
    let stale = run(&f, &sub, confirm("compare", &request));
    assert!(stale.is_err() || stale.unwrap()["status"] == "protected");
    assert_eq!(fs::read(&index).unwrap(), before);
    assert_eq!(fs::read(common.join("index")).unwrap(), remote);
    active(&f);
    if public {
        copies::hosted_replaced(&f, &sub);
        if let Some(kind) = replay {
            println!(
                "Verified Git v{version} {} conflict comparison, three private sides and replacement refusal",
                kind.name()
            );
        } else if multiple {
            println!(
                "Verified Git v{version} two incoming heads, three private sides and replacement refusal"
            );
        } else {
            println!("Verified Git v{version} conflict copies merge={merge} without mutation");
        }
    } else {
        println!("Verified Git v{version} unmerged stages merge={merge} without mutation");
    }
}

#[test]
#[ignore = "Hosted Linux only with disposable Git and supplied process exit"]
fn orchestration_native_conflict_index_handles_real_read_tree_and_deleted_sides_in_v2_and_v3() {
    publish(2, false);
    publish(3, false);
}

#[test]
#[ignore = "Hosted Linux only with real local merge conflict and compressed stage paths"]
fn orchestration_native_conflict_index_checks_a_single_merge_head_and_v4_stage_name_reuse() {
    publish(4, true);
}

#[test]
#[ignore = "Hosted Linux only with real read-tree conflicts and isolated private recovery"]
fn orchestration_native_conflict_copy_preserves_the_three_original_sides_in_git_v2_and_v3() {
    exercise(2, false, true);
    exercise(3, false, true);
}

#[test]
#[ignore = "Hosted Linux only with a real Git single-head merge conflict and private recovery"]
fn orchestration_native_conflict_copy_rechecks_the_exact_v4_merge_and_refuses_replaced_markers() {
    exercise(4, true, true);
}

#[test]
#[ignore = "Hosted Linux only with a real v4 single-head merge and three isolated receipt checks"]
fn orchestration_native_private_receipt_registers_each_v4_conflict_side_of_the_original_publication()
 {
    exercise_mode(4, true, true, true);
    println!("Reconciled all three Git v4 conflict receipts without rewriting any file");
}

#[test]
#[ignore = "Hosted Linux only with an actual single cherry-pick and isolated worktree"]
fn orchestration_native_git_replay_checks_a_single_cherry_pick_and_preserves_every_stage() {
    fixture(2, false, true, false, Some(Replay::Pick));
}

#[test]
#[ignore = "Hosted Linux only with an actual single revert and isolated worktree"]
fn orchestration_native_git_replay_checks_a_single_revert_and_preserves_every_stage() {
    fixture(4, false, true, false, Some(Replay::Undo));
}

#[path = "multi_head_hosted.rs"]
mod multi;
