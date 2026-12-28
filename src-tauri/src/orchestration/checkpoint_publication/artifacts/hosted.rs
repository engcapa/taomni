//! Real Git transactions run only on the hosted disposable runner.
use super::*;

#[test]
#[ignore = "Requires hosted Git and an isolated disposable checkout"]
fn orchestration_native_archived_artifact_retirement_recovers_after_sql_failure() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for crash in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let profile = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let git = |args: &[&str]| WorktreeManager::run_safe_git(&root, args).unwrap();
        git(&["init", "-q", "-b", "main"]);
        let file = root.join("sample");
        std::fs::write(&file, "first").unwrap();
        git(&["add", "sample"]);
        let tree = git(&["write-tree"]);
        let (reference, proof) = publish_artifact(&root, "T-1", "d-1", &tree).unwrap();
        assert_eq!(reference, REF);
        let svc = OrchestrationService::open_persistent(profile.path(), "g").unwrap();
        let run = svc
            .commit(|s| {
                let run = seed(s, &root, &tree);
                if crash {
                    proof.record(s, ID, 5)?;
                }
                Ok(run)
            })
            .unwrap();
        let actor = AuthenticatedPrincipal::desktop_human("main", now_ms());
        let call = |command: Value| {
            execute(
                &svc,
                &actor,
                svc.vault_epoch(),
                json!({
                    "runId":run,"generation":"g","command":command
                }),
            )
        };
        let inspect = || call(json!({"type":"inspect","worktreeId":ID})).unwrap();
        let decide = |ticket: &Value| {
            call(json!({"type":"apply","worktreeId":ID,"confirmed":true,
            "review":ticket["review"],"decision":ticket["decision"]}))
        };
        if !crash {
            let legacy = inspect();
            assert_eq!(legacy["decision"], "register");
            assert_eq!(decide(&legacy).unwrap()["status"], "registered");
            assert!(decide(&legacy).is_err());
            verify_tree(&root, REF, &tree).unwrap();
        }
        let ticket = inspect();
        assert_eq!(ticket["decision"], "remove");
        call(json!({"type":"dismiss","review":ticket["review"]})).unwrap();
        assert!(decide(&ticket).is_err());
        let review = inspect();
        std::fs::write(&file, "newer").unwrap();
        git(&["add", "sample"]);
        let other = git(&["write-tree"]);
        git(&["update-ref", REF, &other, &tree]);
        assert!(decide(&review).is_err());
        verify_tree(&root, REF, &other).unwrap();
        git(&["update-ref", REF, &tree, &other]);
        assert!(decide(&review).is_err());
        let alias = "refs/taomni/consumer";
        git(&["symbolic-ref", alias, REF]);
        assert_eq!(inspect()["status"], "unverified");
        git(&["symbolic-ref", "--delete", alias]);
        let fresh = inspect();
        assert_eq!(fresh["decision"], "remove");
        if crash {
            svc.store_guard()
                .unwrap()
                .conn
                .execute_batch(
                    "CREATE TEMP TRIGGER stop_receipt BEFORE DELETE ON worktree_artifacts
                 BEGIN SELECT RAISE(ABORT,'receipt unavailable'); END;",
                )
                .unwrap();
            assert!(decide(&fresh).is_err());
            assert_eq!(git(&["for-each-ref", "--format=%(refname)", REF]), "");
            svc.store_guard()
                .unwrap()
                .conn
                .execute_batch("DROP TRIGGER stop_receipt")
                .unwrap();
            let missing = inspect();
            assert_eq!(missing["decision"], "recordAbsence");
            assert_eq!(missing["pending"], true);
            assert_eq!(decide(&missing).unwrap()["status"], "absenceRecorded");
        } else {
            assert_eq!(decide(&fresh).unwrap()["status"], "removed");
        }
        assert!(decide(&fresh).is_err());
        assert_eq!(call(json!({"type":"list"})).unwrap()["items"], json!([]));
        assert_eq!(git(&["for-each-ref", "--format=%(refname)", REF]), "");
        assert_eq!(git(&["write-tree"]), other);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "newer");
    }
}
