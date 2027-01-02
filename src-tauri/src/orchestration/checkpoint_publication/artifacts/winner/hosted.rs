//! Hosted Git write-layer acceptance only. Each format gets a new repository.
//! The callbacks exercise the writer's authorization boundary, not the UI or
//! the service's durable intent and review-ticket lifecycle.
use super::{
    Entry, ErrorCode, Repo, View, WorktreeManager, candidate::Candidate, changed, checked_path,
    objects, occupancy, publication,
};
use serde_json::json;
use std::{cell::Cell, fs, path::Path};

const BRANCH: &str = "refs/heads/main";
const ARTIFACT: &str = "refs/taomni/artifacts/worker-1/try-1";
const PRIVATE: &str = "refs/taomni/candidates/worker-1/try-1";
const FILE: &str = "sample.txt";

#[path = "hosted_profile.rs"]
mod profile;

#[test]
#[ignore = "Requires hosted Git and isolated disposable repositories"]
fn orchestration_native_private_winner_candidate_publication() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for format in ["sha1", "sha256"] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let entry = seed(&root, format);
        exercise(&entry);
        observe_existing(&entry);
    }
}

fn seed(root: &Path, format: &str) -> Entry {
    let git = |args: &[&str]| WorktreeManager::run_safe_git(root, args).unwrap();
    git(&[
        "init",
        "-q",
        "-b",
        "main",
        &format!("--object-format={format}"),
    ]);
    assert_eq!(git(&["rev-parse", "--show-object-format"]), format);
    let file = root.join(FILE);
    fs::write(&file, "before\n").unwrap();
    git(&["add", "--", FILE]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@taomni.invalid",
        "commit",
        "--no-gpg-sign",
        "-qm",
        "Original",
    ]);
    let base = git(&["rev-parse", "--verify", BRANCH]);
    fs::write(&file, "winner\n").unwrap();
    git(&["add", "--", FILE]);
    let tree = git(&["write-tree"]);
    git(&["update-ref", ARTIFACT, &tree, ""]);

    // Keep the owner's staged and unstaged changes distinct from both
    // immutable inputs. Neither may be used to construct the commit.
    fs::write(&file, "staged\n").unwrap();
    git(&["add", "--", FILE]);
    fs::write(&file, "unstaged\n").unwrap();
    fs::write(root.join("untracked.txt"), "local\n").unwrap();

    Entry {
        worktree: "wt-try-1".into(),
        task: "worker-1".into(),
        dispatch: "try-1".into(),
        reference: ARTIFACT.into(),
        tree,
        dirty: true,
        preserved: 1_700_000_000_456,
        root: checked_path(root).unwrap().into(),
        checkout: checked_path(&root.join("former")).unwrap().into(),
        fingerprint: "c".repeat(64),
        run: "run-1".into(),
        snapshot: None,
        branch: "race/worker-1".into(),
        base,
        setup: None,
        created: 1_699_000_000_000,
    }
}

fn review(repo: &Repo, entry: &Entry) -> Candidate {
    assert_eq!(
        occupancy::inspect(repo, BRANCH, entry.base.len(), &|| Ok(())).unwrap(),
        "inUse"
    );
    let inspected =
        objects::compare(repo, entry, Some(BRANCH), View::Candidate, 1, || Ok(())).unwrap();
    assert_eq!(
        serde_json::to_value(inspected.files.unwrap()).unwrap(),
        json!([{"path":FILE,"before":"before\n","after":"winner\n"}])
    );
    let expected = Candidate::for_entry(entry).unwrap();
    assert_eq!(expected.reference, PRIVATE);
    assert_eq!(inspected.candidate.unwrap(), expected);
    assert!(!publication::present(repo, &expected, &|| Ok(())).unwrap());
    expected
}

fn assert_no_locks(path: &Path) {
    for item in fs::read_dir(path).unwrap() {
        let item = item.unwrap();
        assert!(!item.file_name().to_string_lossy().ends_with(".lock"));
        if item.file_type().unwrap().is_dir() {
            assert_no_locks(&item.path());
        }
    }
}

fn exercise(entry: &Entry) {
    let repo = objects::repository(&entry.root).unwrap();
    let git = |args: &[&str]| WorktreeManager::run_safe_git(&repo.root, args).unwrap();
    let index = fs::read(repo.common.join("index")).unwrap();
    let intact = |published: Option<&Candidate>| {
        assert_eq!(git(&["symbolic-ref", "HEAD"]), BRANCH);
        assert_eq!(git(&["rev-parse", "--verify", "HEAD"]), entry.base);
        let mut expected = format!(
            "{BRANCH}\t{}\tcommit\t\n{ARTIFACT}\t{}\ttree\t\n",
            entry.base, entry.tree
        );
        if let Some(candidate) = published {
            expected.push_str(&format!("{PRIVATE}\t{}\tcommit\t\n", candidate.object));
        }
        let listing = WorktreeManager::run_safe_git_raw(
            &repo.root,
            &[
                "for-each-ref",
                "--sort=refname",
                "--format=%(refname)%09%(objectname)%09%(objecttype)%09%(symref)",
            ],
        )
        .unwrap();
        assert_eq!(listing, expected);
        assert_eq!(
            git(&["cat-file", "blob", &format!("{ARTIFACT}:{FILE}")]),
            "winner"
        );
        assert_eq!(fs::read(repo.common.join("index")).unwrap(), index);
        assert_eq!(fs::read(repo.root.join(FILE)).unwrap(), b"unstaged\n");
        assert_eq!(
            fs::read(repo.root.join("untracked.txt")).unwrap(),
            b"local\n"
        );
        assert_no_locks(&repo.common);
    };

    let first = review(&repo, entry);
    intact(None);
    let prepared = Cell::new(false);
    let lock = repo.common.join(format!("{PRIVATE}.lock"));
    let attempts = Cell::new(0);
    let denied = publication::publish(
        &repo,
        entry,
        BRANCH,
        &first,
        &|| {
            // Observe Git's lock during the post-prepare source check,
            // outside the short authorization callback.
            if lock.is_file() {
                prepared.set(true);
            }
            Ok(())
        },
        &|send| {
            attempts.set(attempts.get() + 1);
            if attempts.get() == 1 {
                send()
            } else {
                Err(changed())
            }
        },
    );
    assert_eq!(denied.unwrap_err().code, ErrorCode::PreviewStale);
    assert!(prepared.get());
    assert_eq!(attempts.get(), 2);
    assert_eq!(git(&["cat-file", "-t", &first.object]), "commit");
    assert!(!publication::present(&repo, &first, &|| Ok(())).unwrap());
    intact(None);

    // Closing an old reservation is not a publication. The callback must
    // run with absence fenced by Git itself, not just by a second listing.
    let settlements = Cell::new(0);
    publication::settle_absence(&repo, entry, BRANCH, &first, &|| Ok(()), &|finish| {
        assert!(lock.is_file());
        let competing = WorktreeManager::run_safe_git(
            &repo.root,
            &[
                "-c",
                "core.filesRefLockTimeout=0",
                "update-ref",
                "--no-deref",
                PRIVATE,
                &first.object,
                &"0".repeat(entry.base.len()),
            ],
        );
        assert!(
            competing.is_err(),
            "competing writer acquired the private name"
        );
        settlements.set(settlements.get() + 1);
        finish()
    })
    .unwrap();
    assert_eq!(settlements.get(), 1);
    intact(None);

    // A fresh independent inspection precedes the second writer invocation.
    // An otherwise matching loose commit must not look like a saved result.
    let fresh = review(&repo, entry);
    assert_eq!(fresh, first);
    let approvals = Cell::new(0);
    publication::publish(&repo, entry, BRANCH, &fresh, &|| Ok(()), &|send| {
        approvals.set(approvals.get() + 1);
        send()
    })
    .unwrap();
    assert_eq!(approvals.get(), 2);
    assert!(publication::present(&repo, &fresh, &|| Ok(())).unwrap());
    intact(Some(&fresh));

    assert!(
        publication::settle_absence(&repo, entry, BRANCH, &fresh, &|| Ok(()), &|_| {
            panic!("a present private name must never close an absent reservation")
        })
        .is_err()
    );
    intact(Some(&fresh));

    let who = "Taomni review <candidate@taomni.invalid> 1700000000 +0000";
    let expected = format!(
        "tree {}\nparent {}\nauthor {who}\ncommitter {who}\n\nReview saved race winner\n",
        entry.tree, entry.base
    );
    let raw =
        WorktreeManager::run_safe_git_raw(&repo.root, &["cat-file", "commit", PRIVATE]).unwrap();
    assert_eq!(raw, expected);
    assert_eq!(
        git(&["rev-parse", "--verify", &format!("{PRIVATE}^")]),
        entry.base
    );
    assert_eq!(
        git(&["rev-parse", "--verify", &format!("{PRIVATE}^{{tree}}")]),
        entry.tree
    );

    assert!(objects::compare(&repo, entry, Some(BRANCH), View::Candidate, 1, || Ok(())).is_err());
    let duplicate = publication::publish(&repo, entry, BRANCH, &fresh, &|| Ok(()), &|_| {
        panic!("an occupied name must fail before either authorized write")
    });
    assert_eq!(duplicate.unwrap_err().code, ErrorCode::PreviewStale);
    let receipt = objects::compare(&repo, entry, None, View::Receipt, 1, || Ok(())).unwrap();
    assert!(receipt.files.is_none() && receipt.candidate.is_none());
    assert!(publication::present(&repo, &fresh, &|| Ok(())).unwrap());
    intact(Some(&fresh));
}

/// Simulate someone else moving an unused branch in an isolated fixture.
/// The production operation only observes all three refs and verifies the
/// exact original file policy; it has no branch-update or retry callback.
fn observe_existing(entry: &Entry) {
    let repo = objects::repository(&entry.root).unwrap();
    let git = |args: &[&str]| WorktreeManager::run_safe_git(&repo.root, args).unwrap();
    let branch = "refs/heads/fixture-unused";
    let candidate = Candidate::for_entry(entry).unwrap();
    assert!(publication::present(&repo, &candidate, &|| Ok(())).unwrap());
    let zero = "0".repeat(entry.base.len());
    git(&["update-ref", branch, &entry.base, &zero]);
    let root_tree = git(&["rev-parse", "HEAD^{tree}"]);
    let another = git(&[
        "-c",
        "user.name=Independent",
        "-c",
        "user.email=independent@fixture.invalid",
        "commit-tree",
        &root_tree,
        "-p",
        &entry.base,
        "-m",
        "Separate change",
    ]);
    let index = fs::read(repo.common.join("index")).unwrap();
    let check = || Ok(());
    let policy = || {
        let view = objects::compare(&repo, entry, None, View::Receipt, 1, check)?;
        assert!(view.candidate.is_none() && view.files.is_none());
        Ok(())
    };
    let mut prior = entry.base.as_str();
    for (tip, expected) in [
        (entry.base.as_str(), "branchAtOriginalBase"),
        (candidate.object.as_str(), "branchMatchesSaved"),
        (another.as_str(), "branchElsewhere"),
    ] {
        if tip != prior {
            git(&["update-ref", branch, tip, prior]);
        }
        prior = tip;
        let contested = if tip == entry.base {
            &candidate.object
        } else {
            &entry.base
        };
        let calls = Cell::new(0);
        let observation = publication::observe_branch(
            &repo,
            entry,
            branch,
            &candidate,
            &check,
            &policy,
            &|finish| {
                assert!(repo.common.join(format!("{branch}.lock")).is_file());
                assert!(
                    WorktreeManager::run_safe_git(
                        &repo.root,
                        &[
                            "-c",
                            "core.filesRefLockTimeout=0",
                            "update-ref",
                            branch,
                            contested,
                            tip
                        ]
                    )
                    .is_err()
                );
                calls.set(calls.get() + 1);
                finish()
            },
        )
        .unwrap();
        assert_eq!(calls.get(), 1);
        assert_eq!(observation, expected);
        assert_eq!(git(&["rev-parse", branch]), tip);
        assert_eq!(git(&["rev-parse", "HEAD"]), entry.base);
        assert_eq!(git(&["rev-parse", &candidate.reference]), candidate.object);
        assert_eq!(git(&["rev-parse", &entry.reference]), entry.tree);
        assert_eq!(fs::read(repo.common.join("index")).unwrap(), index);
        assert_eq!(fs::read(repo.root.join(FILE)).unwrap(), b"unstaged\n");
        assert_no_locks(&repo.common);
    }
    assert!(
        publication::observe_branch(
            &repo,
            entry,
            branch,
            &candidate,
            &check,
            &|| Err(changed()),
            &|_| panic!("rejected file policy must not release a result")
        )
        .is_err()
    );
    git(&["update-ref", "-d", &candidate.reference, &candidate.object]);
    assert!(
        publication::observe_branch(
            &repo,
            entry,
            branch,
            &candidate,
            &check,
            &policy,
            &|_| panic!("missing private reference must not attest a branch")
        )
        .is_err()
    );
    assert_eq!(git(&["rev-parse", branch]), another);
    assert_no_locks(&repo.common);
}
