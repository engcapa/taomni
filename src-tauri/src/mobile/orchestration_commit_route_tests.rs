//! Hosted HTTP + real Git fixture. Invoked from the mobile route suite.
use super::*;
pub(super) async fn check_mobile_commit(
    http: &reqwest::Client,
    base: &str,
    token: &str,
    ws: &StdPath,
    orch_gen: &str,
    service: &crate::orchestration::service::OrchestrationService,
) {
    let inspect = http
        .post(format!("{base}/api/v1/orchestration/workspace"))
        .bearer_auth(token)
        .json(&json!({"action":"inspect","targetDir":ws,"expectedGeneration":orch_gen}))
        .send()
        .await
        .unwrap();
    assert_eq!(inspect.status(), 200);
    let baseline = inspect.json::<Value>().await.unwrap();
    assert_eq!(baseline["headOid"], "UNBORN");
    assert_eq!(baseline["branchRef"], "refs/heads/main");
    assert_eq!(baseline["worktreeId"].as_str().unwrap().len(), 64);
    std::fs::write(ws.join("included.txt"), "ship-this\n").unwrap();
    std::fs::write(ws.join("pre_staged.txt"), "user-staged-before-mobile\n").unwrap();
    std::fs::write(ws.join("untracked.tmp"), "do-not-stage\n").unwrap();
    // User already staged `pre_staged.txt` in the repo index before mobile commits `included.txt`!
    WorktreeManager::run_safe_git(ws, &["add", "pre_staged.txt"]).unwrap();

    // Wildcard/pathspec magic rejected (403)!
    let r_glob = http
        .post(format!("{base}/api/v1/orchestration/workspace"))
        .bearer_auth(token)
        .json(&json!({
            "action": "commit",
            "expectedGeneration": orch_gen,
            "targetDir": ws,
            "expectedHeadOid": "UNBORN",
            "files": ["*.txt"],
            "authorName": "Alice",
            "authorEmail": "alice@example.invalid",
            "commitMessage": "glob denied"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_glob.status(), 403);

    // Commit ONLY `included.txt`: verify commit diff has ONLY `included.txt`, AND `pre_staged.txt` remains staged!
    let operation_id = uuid::Uuid::new_v4().to_string();
    let r_commit = http
        .post(format!("{base}/api/v1/orchestration/workspace"))
        .bearer_auth(token)
        .json(&json!({
            "action": "commit",
            "expectedGeneration": orch_gen,
            "targetDir": ws,
            "expectedHeadOid": "UNBORN",
            "expectedBranchRef":baseline["branchRef"],
            "expectedWorktreeId":baseline["worktreeId"],
            "files": ["included.txt"],
            "authorName": "Alice",
            "authorEmail": "alice@example.invalid",
            "commitMessage": "isolated commit", "operationId":operation_id
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(r_commit.status(), 200);
    let started: Value = r_commit.json().await.unwrap();
    assert_eq!(started["status"], "running");
    let receipt = wait_commit(http, base, token, ws, orch_gen, &operation_id).await;
    assert_eq!(receipt["status"], "succeeded", "{receipt:?}");
    assert_eq!(receipt["result"]["committedFiles"], json!(["included.txt"]));
    let committed_files =
        WorktreeManager::run_safe_git(ws, &["show", "--pretty=", "--name-only", "HEAD"]).unwrap();
    assert_eq!(committed_files.trim(), "included.txt");
    let still_staged =
        WorktreeManager::run_safe_git(ws, &["diff", "--cached", "--name-only"]).unwrap();
    assert_eq!(
        still_staged.trim(),
        "pre_staged.txt",
        "pre-existing staged file must remain staged and NOT swept into mobile commit!"
    );

    // Simulate an interrupted final receipt after both Git effects.
    service.commit(|store|{
        assert_eq!(store.conn.execute(
            "UPDATE idempotency_keys SET state='in_flight',receipt_json=json_set(receipt_json,'$.status','running','$.result',null)
             WHERE command='mobile.workspace.commit' AND request_id=?1",[&operation_id]).unwrap(),1);
        Ok(())
    }).unwrap();
    let unresolved = wait_commit(http, base, token, ws, orch_gen, &operation_id).await;
    assert_eq!(unresolved["status"], "unknown");
    let mut confirm = json!({"action":"commit_reconcile","operationId":operation_id,"candidateHeadOid":"unrelated",
        "targetDir":ws,"expectedGeneration":orch_gen});
    let post = |body: &Value| {
        http.post(format!("{base}/api/v1/orchestration/workspace"))
            .bearer_auth(token)
            .json(body)
    };
    assert!(!post(&confirm).send().await.unwrap().status().is_success());
    confirm["candidateHeadOid"] = receipt["result"]["headOid"].clone();
    let resolved: Value = post(&confirm)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(resolved["status"], "succeeded");
    assert_eq!(resolved["result"], receipt["result"]);

    // A legitimate concurrent desktop index lock must not be acquired or
    // removed by a second mobile operation. A selected staged version that
    // differs from both HEAD and the working file is also protected.
    let head = receipt["result"]["headOid"].as_str().unwrap();
    assert_eq!(receipt["publication"]["candidateHeadOid"], head);
    assert!(
        receipt["publication"]["indexAfterSha256"]
            .as_str()
            .is_some_and(|s| s.len() == 64)
    );
    let lock = ws.join(".git/index.lock");
    std::fs::write(&lock, b"other Git owns this lock").unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    let mut request = json!({"action":"commit","expectedGeneration":orch_gen,"targetDir":ws,"expectedHeadOid":head,"expectedBranchRef":baseline["branchRef"],"expectedWorktreeId":baseline["worktreeId"],"files":["pre_staged.txt"],"authorName":"Alice","authorEmail":"alice@example.invalid","commitMessage":"lock conflict","operationId":id});
    assert!(
        http.post(format!("{base}/api/v1/orchestration/workspace"))
            .bearer_auth(token)
            .json(&request)
            .send()
            .await
            .unwrap()
            .status()
            .is_success()
    );
    let blocked = wait_commit(http, base, token, ws, orch_gen, &id).await;
    assert_eq!(blocked["error"], "index_conflict");
    assert_eq!(std::fs::read(&lock).unwrap(), b"other Git owns this lock");
    std::fs::remove_file(&lock).unwrap();
    std::fs::write(ws.join("pre_staged.txt"), "new working copy\n").unwrap();
    let id2 = uuid::Uuid::new_v4().to_string();
    request["operationId"] = json!(id2);
    assert!(
        http.post(format!("{base}/api/v1/orchestration/workspace"))
            .bearer_auth(token)
            .json(&request)
            .send()
            .await
            .unwrap()
            .status()
            .is_success()
    );
    let blocked = wait_commit(http, base, token, ws, orch_gen, &id2).await;
    assert_eq!(blocked["error"], "index_conflict");
    assert_eq!(
        WorktreeManager::run_safe_git(ws, &["rev-parse", "HEAD"]).unwrap(),
        head
    );
    assert_eq!(
        WorktreeManager::run_safe_git(ws, &["show", ":pre_staged.txt"]).unwrap(),
        "user-staged-before-mobile"
    );

    // Same OID on another ref must not inherit the inspected checkout.
    let current: Value =
        post(&json!({"action":"inspect","targetDir":ws,"expectedGeneration":orch_gen}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    assert_eq!(current["headOid"], head);
    WorktreeManager::run_safe_git(ws, &["branch", "same-oid"]).unwrap();
    WorktreeManager::run_safe_git(ws, &["symbolic-ref", "HEAD", "refs/heads/same-oid"]).unwrap();
    for (branch, identity) in [
        ("refs/heads/main", current["worktreeId"].clone()),
        ("refs/heads/same-oid", json!("wrong-worktree")),
    ] {
        let id = uuid::Uuid::new_v4().to_string();
        request["operationId"] = json!(id);
        request["expectedBranchRef"] = json!(branch);
        request["expectedWorktreeId"] = identity;
        post(&request)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
        let blocked = wait_commit(http, base, token, ws, orch_gen, &id).await;
        assert_eq!(blocked["error"], "head_mismatch");
        assert_eq!(
            WorktreeManager::run_safe_git(ws, &["rev-parse", "HEAD"]).unwrap(),
            head
        );
    }
    WorktreeManager::run_safe_git(ws, &["symbolic-ref", "HEAD", "refs/heads/main"]).unwrap();
}
