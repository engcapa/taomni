//! Round 5 P0 regression tests (R5-03):
//! Unified `domain_dispatch.rs` authorization across SQLite, backup, infra, personal data,
//! browser, media/MFA, plugin, and delegation with zero trust in caller self-reported grants.

use super::contract::{
    AuthenticatedPrincipal, ErrorCode, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest,
    PrincipalRole,
};
use super::service::OrchestrationService;
use super::store::now_ms;
use rusqlite::params;
use serde_json::{Value, json};

fn human() -> AuthenticatedPrincipal {
    AuthenticatedPrincipal::desktop_human("main", now_ms())
}

fn bound_principal(
    role: PrincipalRole,
    run_id: &str,
    dispatch_id: &str,
    epoch: u64,
) -> AuthenticatedPrincipal {
    AuthenticatedPrincipal {
        subject: format!("{role:?}:{dispatch_id}"),
        role,
        channel: "cli".into(),
        device_id: None,
        run_id: Some(run_id.into()),
        dispatch_id: Some(dispatch_id.into()),
        epoch: Some(epoch),
        audience: "cli".into(),
        authenticated_at_ms: now_ms(),
    }
}

fn exec(
    svc: &OrchestrationService,
    principal: &AuthenticatedPrincipal,
    req_id: &str,
    command: &str,
    params: Value,
) -> super::contract::OrchestrationResponse {
    svc.execute(
        principal,
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: req_id.into(),
            command: command.into(),
            params,
        },
    )
}

#[test]
fn r5_03_domain_dispatch_unified_auth_blocks_missing_action_and_self_reported_grants() {
    let dir = tempfile::tempdir().unwrap();
    let wt_dir = dir.path().join("bound-wt");
    let outside_dir = dir.path().join("outside");
    std::fs::create_dir_all(&wt_dir).unwrap();
    std::fs::create_dir_all(&outside_dir).unwrap();
    std::fs::write(wt_dir.join("readme.txt"), "inside worktree\n").unwrap();

    let inside_db = wt_dir.join("inside.sqlite");
    let outside_db = outside_dir.join("outside.sqlite");
    for db_p in [&inside_db, &outside_db] {
        let c = rusqlite::Connection::open(db_p).unwrap();
        c.execute_batch("CREATE TABLE t(id INT); INSERT INTO t VALUES (1);")
            .unwrap();
    }

    let svc = OrchestrationService::open_persistent(dir.path(), "gen-r5-03").unwrap();
    let h = human();
    let run_id = exec(
        &svc,
        &h,
        "r503-run",
        "run.create",
        json!({ "projectId": wt_dir.to_string_lossy(), "baseRef": "main", "objective": "Domain authz", "leadAgent": "Claude Code" }),
    )
    .result
    .unwrap()["runId"]
        .as_str()
        .unwrap()
        .to_string();
    let task_id = exec(
        &svc,
        &h,
        "r503-task",
        "task.create",
        json!({
            "runId": run_id,
            "title": "Narrow worker",
            "agentId": "Claude Code",
            "requestedScope": ["worktree:read", "workspace.read"]
        }),
    )
    .result
    .unwrap()["taskId"]
        .as_str()
        .unwrap()
        .to_string();
    let claim = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    svc.commit(|s| s.mark_dispatch_active(&claim.dispatch_id, now_ms()))
        .unwrap();
    svc.commit(|s| {
        s.conn
            .execute(
                "INSERT INTO worktrees (id, run_id, task_id, repo_root, worktree_path, branch, base_commit, owner_dispatch_id, quarantined, created_at)
                 VALUES ('wt-r503', ?1, ?2, ?3, ?3, 'main', '0000', ?4, 0, ?5)",
                params![run_id, task_id, wt_dir.to_string_lossy().as_ref(), claim.dispatch_id, now_ms()],
            )
            .unwrap();
        Ok(())
    })
    .unwrap();

    let worker = bound_principal(
        PrincipalRole::Worker,
        &run_id,
        &claim.dispatch_id,
        claim.epoch as u64,
    );

    // Sanity check: granted `workspace.read` succeeds.
    assert!(
        exec(
            &svc,
            &worker,
            "r503-ok-read",
            "domain.execute",
            json!({ "action": "workspace.read", "path": "readme.txt" }),
        )
        .ok
    );

    // Active grant EXISTS (`["worktree:read", "workspace.read"]`), but lacks ALL of the following actions!
    // Every single entry MUST be rejected with ScopeDenied BEFORE touching resources or returning ToolUnavailable!
    let missing_action_cases: Vec<(&str, Value)> = vec![
        (
            "db.qualify_sqlite",
            json!({ "action": "db.qualify_sqlite", "dbPath": inside_db.to_string_lossy() }),
        ),
        (
            "db.list_tables",
            json!({ "action": "db.list_tables", "engine": "sqlite", "dbPath": inside_db.to_string_lossy() }),
        ),
        (
            "db.describe_table",
            json!({ "action": "db.describe_table", "engine": "sqlite", "dbPath": inside_db.to_string_lossy(), "tableName": "t" }),
        ),
        (
            "db.query",
            json!({ "action": "db.query", "engine": "sqlite", "dbPath": inside_db.to_string_lossy(), "sql": "SELECT 1" }),
        ),
        ("backup.status", json!({ "action": "backup.status" })),
        (
            "backup.trigger",
            json!({ "action": "backup.trigger", "humanConfirmed": true }),
        ),
        (
            "storage.presign",
            json!({ "action": "storage.presign", "method": "GET", "ttlSecs": 60, "objectKey": "pub/a", "allowedBucketPrefix": "pub/" }),
        ),
        (
            "storage.list_buckets",
            json!({ "action": "storage.list_buckets" }),
        ),
        (
            "document.edit",
            json!({ "action": "document.edit", "worktreeRoot": wt_dir.to_string_lossy(), "path": "x.md", "content": "hi" }),
        ),
        (
            "notes.write",
            json!({ "action": "notes.write", "worktreeRoot": wt_dir.to_string_lossy(), "path": "n.md", "content": "hi" }),
        ),
        (
            "search.history",
            json!({"action":"search.history","runId":run_id,"query":"Domain"}),
        ),
        (
            "viewer.read",
            json!({"action":"viewer.read","path":"readme.txt"}),
        ),
        (
            "archive.list",
            json!({"action":"archive.list","archivePath":wt_dir.join("a.zip").to_string_lossy()}),
        ),
        (
            "archive.extract",
            json!({ "action": "archive.extract", "archivePath": wt_dir.join("a.zip").to_string_lossy(), "destDir": outside_dir.to_string_lossy() }),
        ),
        (
            "server.start",
            json!({ "action": "server.start", "bindAddr": "127.0.0.1", "ttlSecs": 60 }),
        ),
        (
            "mail.search",
            json!({ "action": "mail.search", "personalDataGrant": true, "dispatchHasPublicCodeEgress": false }),
        ),
        (
            "calendar.list",
            json!({ "action": "calendar.list", "personalDataGrant": true, "dispatchHasPublicCodeEgress": false }),
        ),
        (
            "contacts.search",
            json!({ "action": "contacts.search", "personalDataGrant": true, "dispatchHasPublicCodeEgress": false }),
        ),
        (
            "browser.navigate",
            json!({
                "action": "browser.navigate",
                "userDataDir": wt_dir.join("sandbox-prof").to_string_lossy(),
                "personalProfileDir": outside_dir.to_string_lossy(),
                "targetUrl": "https://example.com",
                "domainAllowlist": ["example.com"]
            }),
        ),
        (
            "capture.screenshot",
            json!({ "action": "capture.screenshot", "selectedWindowId": "w1" }),
        ),
        (
            "ocr.recognize",
            json!({ "action": "ocr.recognize", "egressPolicy": "cloud", "cloudOptIn": true }),
        ),
        (
            "voice.transcribe",
            json!({ "action": "voice.transcribe", "egressPolicy": "cloud", "cloudOptIn": true }),
        ),
        (
            "mfa.authorize_authentication",
            json!({ "action": "mfa.authorize_authentication", "targetId": "ssh-1", "authRoundId": "r1" }),
        ),
        (
            "plugin.invoke",
            json!({ "action": "plugin.invoke", "pluginSlug": "mail", "command": "mail.search" }),
        ),
        (
            "delegate.task",
            json!({
                "action": "delegate.task",
                "runId": run_id,
                "parentTaskId": task_id,
                "title": "Unpermitted delegate",
                "agentId": "Codex",
                "requestedScope": ["worktree:read"],
                "spec": {},
                "strictBudget": false
            }),
        ),
    ];

    for (idx, (label, payload)) in missing_action_cases.into_iter().enumerate() {
        let resp = exec(
            &svc,
            &worker,
            &format!("r503-deny-{idx}-{label}"),
            "domain.execute",
            payload,
        );
        assert!(
            !resp.ok,
            "R5-03: Worker lacking action '{label}' MUST be denied! got {resp:?}"
        );
        let code = resp.error.as_ref().unwrap().code;
        assert_eq!(
            code,
            ErrorCode::ScopeDenied,
            "R5-03: Worker lacking action '{label}' MUST fail with ScopeDenied (not {code:?})! resp={resp:?}"
        );
    }

    // Grant specific actions in BOTH `tasks.requested_scope_json` and `grants`, and verify resource scope
    // + anti-self-report enforcement!
    svc.commit(|s| {
        let actions = json!([
            "worktree:read",
            "workspace.read",
            "db.list_tables",
            "mail.search",
            "browser.navigate",
            "ocr.recognize",
            "storage.presign",
            "document.edit",
            "archive.list",
            "archive.extract",
            "viewer.read",
            "search.history"
        ])
        .to_string();
        s.conn
            .execute(
                "UPDATE tasks SET requested_scope_json = ?2 WHERE id = ?1",
                params![task_id, actions],
            )
            .unwrap();
        s.conn
            .execute(
                "UPDATE grants SET actions_json = ?2, labels_json = '[\"public\",\"internal\"]', destinations_json = '[\"local\",\"local:workspace\",\"local:desktop\"]' WHERE dispatch_id = ?1",
                params![claim.dispatch_id, actions],
            )
            .unwrap();
        Ok(())
    })
    .unwrap();

    let plan = super::approval::OperationPlan {
        run_id: run_id.clone(),
        task_id: task_id.clone(),
        dispatch_id: claim.dispatch_id.clone(),
        target_id: "ticket.md".into(),
        command: "document.edit".into(),
        canonical_args: json!({"action":"document.edit","worktreeRoot":wt_dir,"path":"ticket.md","content":"approved","expectedSha256":"ABSENT"}),
        person_only: true,
        owner_label: "main".into(),
        preview: json!({"path":"ticket.md"}),
        expires_at_ms: None,
    };
    let (ticket, hash, _) = svc.commit(|s| s.create_approval(&plan, now_ms())).unwrap();
    assert!(exec(&svc,&h,"r503-human","approval.decide",json!({
        "approvalId":ticket,"expectedRevision":1,"expectedOwnerLabel":"main","previewHash":hash,"decision":"allow"
    })).ok);
    let edit = |id: &str, content: &str| {
        exec(
            &svc,
            &worker,
            id,
            "domain.execute",
            json!({
                "action":"document.edit","path":"ticket.md","content":content,"expectedSha256":"ABSENT","approvalId":ticket
            }),
        )
    };
    assert!(!edit("r503-tampered", "modified").ok);
    assert!(!wt_dir.join("ticket.md").exists());
    let result = edit("r503-approved", "approved");
    assert!(result.ok, "{result:?}");
    assert_eq!(
        std::fs::read_to_string(wt_dir.join("ticket.md")).unwrap(),
        "approved"
    );
    assert!(!edit("r503-replay", "approved").ok);

    #[cfg(target_os = "linux")]
    worker_undo(&svc, &worker, &wt_dir);

    // 1. SQLite DB outside bound worktree MUST be denied even when `db.list_tables` IS granted!
    let outside_db_resp = exec(
        &svc,
        &worker,
        "r503-db-outside",
        "domain.execute",
        json!({ "action": "db.list_tables", "engine": "sqlite", "dbPath": outside_db.to_string_lossy() }),
    );
    assert!(!outside_db_resp.ok);
    assert_eq!(outside_db_resp.error.unwrap().code, ErrorCode::ScopeDenied);

    // 2. SQLite DB inside bound worktree succeeds when `db.list_tables` IS granted!
    let inside_db_resp = exec(
        &svc,
        &worker,
        "r503-db-inside",
        "domain.execute",
        json!({ "action": "db.list_tables", "engine": "sqlite", "dbPath": inside_db.to_string_lossy() }),
    );
    assert!(inside_db_resp.ok, "{inside_db_resp:?}");

    // 3. `mail.search` with self-reported `personalDataGrant: true` MUST STILL BE DENIED when DB grant
    //    does NOT carry `confidential` label and `local:personal` destination!
    let mail_self_report = exec(
        &svc,
        &worker,
        "r503-mail-self-report",
        "domain.execute",
        json!({ "action": "mail.search", "personalDataGrant": true, "dispatchHasPublicCodeEgress": false }),
    );
    assert!(!mail_self_report.ok);
    assert_eq!(
        mail_self_report.error.unwrap().code,
        ErrorCode::ScopeDenied,
        "R5-03: Caller self-reported personalDataGrant MUST NEVER bypass DB grant labels/destinations!"
    );

    // 4. `browser.navigate` with caller-supplied `domainAllowlist: ["evil.example"]` MUST BE DENIED
    //    because DB grant has no `browser:sandbox` / `browser:host:evil.example` destination!
    let browser_self_allow = exec(
        &svc,
        &worker,
        "r503-browser-self-allow",
        "domain.execute",
        json!({
            "action": "browser.navigate",
            "userDataDir": wt_dir.join("sb").to_string_lossy(),
            "personalProfileDir": outside_dir.to_string_lossy(),
            "targetUrl": "https://evil.example/steal",
            "domainAllowlist": ["evil.example"]
        }),
    );
    assert!(!browser_self_allow.ok);
    assert_eq!(
        browser_self_allow.error.unwrap().code,
        ErrorCode::ScopeDenied,
        "R5-03: Caller self-reported domainAllowlist MUST NEVER authorize browser domains!"
    );

    // 5. `ocr.recognize` with `egressPolicy: "cloud", cloudOptIn: true` MUST BE DENIED without `cloud:llm` in DB grant!
    let ocr_self_cloud = exec(
        &svc,
        &worker,
        "r503-ocr-self-cloud",
        "domain.execute",
        json!({ "action": "ocr.recognize", "egressPolicy": "cloud", "cloudOptIn": true }),
    );
    assert!(!ocr_self_cloud.ok);
    assert_eq!(
        ocr_self_cloud.error.unwrap().code,
        ErrorCode::ScopeDenied,
        "R5-03: Caller self-reported cloudOptIn MUST NEVER authorize cloud egress!"
    );

    // 6. `storage.presign` with caller-supplied `allowedBucketPrefix: "pub/"` MUST BE DENIED without `storage:object` + `storage:prefix:pub/`!
    let storage_self_prefix = exec(
        &svc,
        &worker,
        "r503-storage-self-prefix",
        "domain.execute",
        json!({ "action": "storage.presign", "method": "GET", "ttlSecs": 60, "objectKey": "pub/a", "allowedBucketPrefix": "pub/" }),
    );
    assert!(!storage_self_prefix.ok);
    assert_eq!(
        storage_self_prefix.error.unwrap().code,
        ErrorCode::ScopeDenied
    );

    // Core Viewer reads actual bounded text using the same live grant.
    let view = |id: &str, path: &str, max: u64| {
        exec(
            &svc,
            &worker,
            id,
            "domain.execute",
            json!({"action":"viewer.read","path":path,"maxBytes":max}),
        )
    };
    let viewed = view("r28-viewer", "readme.txt", 1024);
    assert!(viewed.ok, "{viewed:?}");
    let viewed = viewed.result.unwrap();
    assert_eq!(viewed["content"], "inside worktree\n");
    assert_eq!(viewed["sha256"].as_str().unwrap().len(), 64);
    assert_eq!(
        view("r28-viewer-limit", "readme.txt", 4)
            .error
            .unwrap()
            .code,
        ErrorCode::ScopeDenied
    );
    assert_eq!(
        view("r28-viewer-outside", "../outside/readme.txt", 1024)
            .error
            .unwrap()
            .code,
        ErrorCode::ScopeDenied
    );
    std::fs::write(wt_dir.join(".private.md"), "not a viewer document").unwrap();
    assert_eq!(
        view("r28-viewer-private", ".private.md", 1024)
            .error
            .unwrap()
            .code,
        ErrorCode::ScopeDenied
    );

    // New listing uses the real archive bytes, the explicit worktree grant,
    // and the same digest the extraction preview will require.
    let archive_path = wt_dir.join("preview.zip");
    {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&archive_path).unwrap());
        zip.start_file("inside.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"preview payload").unwrap();
        zip.finish().unwrap();
    }
    let listed = exec(
        &svc,
        &worker,
        "r28-archive-list",
        "domain.execute",
        json!({"action":"archive.list","archivePath":"preview.zip"}),
    );
    assert!(listed.ok, "{listed:?}");
    let listing = listed.result.unwrap();
    assert_eq!(listing["entries"][0]["path"], "inside.txt");
    assert_eq!(listing["entries"][0]["bytes"], 15);
    assert_eq!(listing["archiveSha256"].as_str().unwrap().len(), 64);
    let outside = exec(
        &svc,
        &worker,
        "r28-archive-outside",
        "domain.execute",
        json!({"action":"archive.list","archivePath":outside_dir.join("outside.zip").to_string_lossy()}),
    );
    assert_eq!(outside.error.unwrap().code, ErrorCode::ScopeDenied);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&archive_path, wt_dir.join("archive-alias.zip")).unwrap();
        let alias = exec(
            &svc,
            &worker,
            "r28-archive-alias",
            "domain.execute",
            json!({"action":"archive.list","archivePath":"archive-alias.zip"}),
        );
        assert_eq!(alias.error.unwrap().code, ErrorCode::ScopeDenied);
    }
    let archive_path = archive_path.canonicalize().unwrap();
    let extract_dest = wt_dir.canonicalize().unwrap().join("extracted");
    let canonical = json!({"action":"archive.extract", "archivePath":archive_path,
        "destDir":extract_dest, "expectedArchiveSha256":listing["archiveSha256"]});
    let plan = super::approval::OperationPlan {
        run_id: run_id.clone(),
        task_id: task_id.clone(),
        dispatch_id: claim.dispatch_id.clone(),
        target_id: extract_dest.to_string_lossy().into_owned(),
        command: "archive.extract".into(),
        canonical_args: canonical.clone(),
        person_only: true,
        owner_label: "main".into(),
        preview: json!({"destDir":extract_dest,"archiveSha256":listing["archiveSha256"]}),
        expires_at_ms: None,
    };
    let (aid, hash, _) = svc.commit(|s| s.create_approval(&plan, now_ms())).unwrap();
    assert!(exec(&svc,&h,"r28-archive-human","approval.decide",json!({
        "approvalId":aid,"expectedRevision":1,"expectedOwnerLabel":"main","previewHash":hash,"decision":"allow"
    })).ok);
    let mut params = canonical;
    params["approvalId"] = json!(aid);
    // Invalid or misspelled single-member requests cannot consume a
    // valid approval for the complete snapshot, even with its exact digest.
    for (key, field, value) in [
        ("null", "entryPath", Value::Null),
        ("list", "entryPath", json!(["inside.txt"])),
        ("case", "EntryPath", json!("inside.txt")),
        ("dir", "entryPath", json!("inside.txt/")),
    ] {
        let mut malformed = params.clone();
        malformed[field] = value;
        let result = exec(
            &svc,
            &worker,
            &format!("r2015-archive-{key}"),
            "domain.execute",
            malformed,
        );
        assert_eq!(result.error.unwrap().code, ErrorCode::InvalidInput);
        assert!(!extract_dest.exists());
    }
    let mut wrong = params.clone();
    wrong["destDir"] = json!(outside_dir.join("denied"));
    assert!(
        !exec(
            &svc,
            &worker,
            "r28-archive-wrong-dest",
            "domain.execute",
            wrong
        )
        .ok
    );
    assert!(!outside_dir.join("denied").exists());
    let extracted = exec(
        &svc,
        &worker,
        "r28-archive-extract",
        "domain.execute",
        params.clone(),
    );
    #[cfg(unix)]
    {
        assert!(extracted.ok, "{extracted:?}");
        assert_eq!(
            std::fs::read(extract_dest.join("inside.txt")).unwrap(),
            b"preview payload"
        );
    }
    #[cfg(not(unix))]
    {
        // Production private stage cannot be proven on this host yet, so no
        // weaker per-worktree extraction may be substituted.
        assert_eq!(extracted.error.unwrap().code, ErrorCode::ToolUnavailable);
        assert!(!extract_dest.exists());
    }
    assert!(!exec(&svc, &worker, "r28-archive-reuse", "domain.execute", params).ok);

    // 7. `document.edit` targeting outside worktree via forged `worktreeRoot` MUST BE DENIED!
    let doc_outside = exec(
        &svc,
        &worker,
        "r503-doc-outside",
        "domain.execute",
        json!({
            "action": "document.edit",
            "worktreeRoot": outside_dir.to_string_lossy(),
            "path": "pwn.md",
            "content": "bad"
        }),
    );
    assert!(!doc_outside.ok);
    assert_eq!(doc_outside.error.unwrap().code, ErrorCode::ScopeDenied);

    // Actual FTS5 history uses a separate exact Run destination, never a caller corpus or implicit file grant.
    let query = |id: &str, principal: &AuthenticatedPrincipal, target: &str, confirmed: bool| {
        exec(
            &svc,
            principal,
            id,
            "domain.execute",
            json!({"action":"search.history","runId":target,"query":"Domain authz","humanConfirmed":confirmed,"corpus":["fake"]}),
        )
    };
    assert_eq!(
        query("r30-history-no-dest", &worker, &run_id, false)
            .error
            .unwrap()
            .code,
        ErrorCode::ScopeDenied
    );
    svc.commit(|s| {
        let dest = json!(["local:desktop", format!("history:run:{run_id}")]).to_string();
        s.conn
            .execute(
                "UPDATE grants SET destinations_json=?2 WHERE dispatch_id=?1",
                params![claim.dispatch_id, dest],
            )
            .unwrap();
        Ok(())
    })
    .unwrap();
    let history = query("r30-history", &worker, &run_id, false);
    assert!(history.ok, "{history:?}");
    assert!(
        history.result.unwrap()["hits"]
            .as_array()
            .unwrap()
            .iter()
            .any(|h| h["source"] == "run" && h["entityId"] == run_id)
    );
    assert_eq!(
        query("r30-history-other", &worker, "other-run", false)
            .error
            .unwrap()
            .code,
        ErrorCode::ScopeDenied
    );
    assert_eq!(
        query("r30-history-human-unconfirmed", &h, &run_id, false)
            .error
            .unwrap()
            .code,
        ErrorCode::HumanRequired
    );
    assert!(query("r30-history-human", &h, &run_id, true).ok);

    // 8. Even when `confidential` + `local:personal` ARE granted in DB, mixing with public egress
    //    (`cloud:llm` in DB destinations) MUST deny `mail.search` even if caller sends `dispatchHasPublicCodeEgress: false`!
    svc.commit(|s| {
        s.conn
            .execute(
                "UPDATE grants SET labels_json = '[\"public\",\"internal\",\"confidential\"]',
                 destinations_json = '[\"local\",\"local:workspace\",\"local:desktop\",\"local:personal\",\"cloud:llm\"]'
                 WHERE dispatch_id = ?1",
                params![claim.dispatch_id],
            )
            .unwrap();
        Ok(())
    })
    .unwrap();
    let mail_mixed = exec(
        &svc,
        &worker,
        "r503-mail-mixed-egress",
        "domain.execute",
        json!({ "action": "mail.search", "personalDataGrant": true, "dispatchHasPublicCodeEgress": false }),
    );
    assert!(!mail_mixed.ok);
    assert_eq!(mail_mixed.error.unwrap().code, ErrorCode::ScopeDenied);
    // Removing cloud:llm does not turn a writable code context with object
    // storage or an attached worktree into an isolated personal session.
    svc.commit(|s| {
        s.conn.execute("UPDATE grants SET destinations_json='[\"local:personal\",\"storage:object\"]' WHERE dispatch_id=?1",[&claim.dispatch_id]).unwrap();
        Ok(())
    }).unwrap();
    let object_mixed = exec(
        &svc,
        &worker,
        "r29-mail-object-mixed",
        "domain.execute",
        json!({"action":"mail.search","dispatchHasPublicCodeEgress":false}),
    );
    let error = object_mixed.error.unwrap();
    assert_eq!(error.code, ErrorCode::ScopeDenied);
    assert_eq!(
        error.message_key,
        "orch.error.personalDataMixedWithPublicEgressDenied"
    );
    svc.commit(|s| {
        s.conn
            .execute(
                "UPDATE grants SET destinations_json='[\"local:personal\"]' WHERE dispatch_id=?1",
                [&claim.dispatch_id],
            )
            .unwrap();
        Ok(())
    })
    .unwrap();
    let still_code = exec(
        &svc,
        &worker,
        "r29-mail-with-code-tree",
        "domain.execute",
        json!({"action":"mail.search"}),
    );
    assert_eq!(still_code.error.unwrap().code, ErrorCode::ScopeDenied);

    // 9. Expired DB grant MUST be rejected immediately!
    svc.commit(|s| {
        s.conn
            .execute(
                "UPDATE grants SET expires_at = ?2 WHERE dispatch_id = ?1",
                params![claim.dispatch_id, now_ms() - 10_000],
            )
            .unwrap();
        Ok(())
    })
    .unwrap();
    let expired_resp = exec(
        &svc,
        &worker,
        "r503-expired",
        "domain.execute",
        json!({ "action": "workspace.read", "path": "readme.txt" }),
    );
    assert!(!expired_resp.ok);
    assert_eq!(expired_resp.error.unwrap().code, ErrorCode::Unauthorized);
}

#[cfg(target_os = "linux")]
#[path = "worker_undo_test.rs"]
mod undo;
#[cfg(target_os = "linux")]
use undo::worker_undo;
