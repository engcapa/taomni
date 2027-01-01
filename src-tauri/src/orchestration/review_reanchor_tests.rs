//! Persisted snapshot metadata only. No Git, filesystem checkout or IPC.
use super::*;
use crate::orchestration::diff_review::CapturedDiffSnapshot;

const TASK: &str = "task";

fn snapshot(
    s: &OrchestrationStore,
    rev: u32,
    path: &str,
    renamed: Option<&str>,
) -> CapturedDiffSnapshot {
    let lines = if rev == 1 {
        json!([
            {"line":1,"kind":"ctx","text":"moved"},
            {"line":2,"kind":"ctx","text":"duplicate"},
            {"line":3,"kind":"add","text":"prior"},
            {"line":4,"kind":"add","text":""},
            {"line":5,"kind":"ctx","text":"duplicate"}
        ])
    } else {
        json!([
            {"line":1,"kind":"add","text":"header"},
            {"line":2,"kind":"ctx","text":"moved"},
            {"line":3,"kind":"ctx","text":"duplicate"},
            {"line":4,"kind":"del","text":"prior"},
            {"line":4,"kind":"add","text":"updated"},
            {"line":5,"kind":"add","text":""},
            {"line":6,"kind":"ctx","text":"duplicate"},
            {"line":7,"kind":"del","text":"removed"}
        ])
    };
    let snap = CapturedDiffSnapshot {
        snapshot_id: format!("s{rev}"),
        task_id: TASK.into(),
        revision: rev,
        base_commit: "f".repeat(40),
        file_path: path.into(),
        old_path: renamed.map(str::to_owned),
        base_blob: "a".repeat(40),
        reviewed_blob: if rev == 1 {
            "b".repeat(40)
        } else {
            "c".repeat(40)
        },
        lines: serde_json::from_value(lines.clone()).unwrap(),
        viewed: false,
    };
    s.conn.execute(
        "INSERT INTO review_snapshots(snapshot_id,task_id,revision,repo_root,base_commit,file_path,old_path,
             base_blob,reviewed_blob,diff_lines_json,created_at)
         VALUES(?1,'task',?2,'/fixture',?3,?4,?5,?6,?7,?8,?9)",
        params![snap.snapshot_id,rev,snap.base_commit,snap.file_path,snap.old_path,snap.base_blob,
            snap.reviewed_blob,lines.to_string(),rev*10]).unwrap();
    snap
}

fn seed(s: &mut OrchestrationStore, sent: bool) {
    s.conn.execute_batch(
        "INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,policy_version,state,created_at)
            VALUES('run','fixture','main','test','desktop-human','Claude Code','supervised.v1','active',1);
         INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
            VALUES('task','run','review','Claude Code','branch','{}','[]','ready',2,2);").unwrap();
    snapshot(s, 1, "a.rs", None);
    s.review_command(
        "review.annotate",
        &json!({"id":"original","taskId":TASK,"snapshotId":"s1",
        "body":"  do not forward automatically  ","startLine":3,"endLine":4}),
        "desktop-human",
        11,
    )
    .unwrap();
    if sent {
        s.review_command(
            "review.send",
            &json!({"taskId":TASK,"snapshotId":"s1","ids":["original"]}),
            "desktop-human",
            12,
        )
        .unwrap();
    }
}

fn setup(sent: bool) -> OrchestrationStore {
    let mut s = OrchestrationStore::open_in_memory("review-g").unwrap();
    seed(&mut s, sent);
    let next = snapshot(&s, 2, "a.rs", None);
    s.preserve_review_anchors(&next, 21).unwrap();
    s
}

fn view(s: &OrchestrationStore, id: &str) -> Value {
    let mut tasks = s.list_tasks_json(None).unwrap();
    s.project_reviews(&mut tasks)
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == id)
        .cloned()
        .unwrap_or(Value::Null)
}

fn move_request() -> Value {
    json!({"taskId":TASK,"snapshotId":"s2","generation":"review-g","id":"new","filePath":"a.rs",
        "startLine":4,"endLine":5,"baseBlob":"a".repeat(40),"reviewedBlob":"c".repeat(40),
        "reanchor":{"id":"original","revision":"2","snapshotId":"s1","filePath":"a.rs",
        "startLine":3,"endLine":4,"baseBlob":"a".repeat(40),"reviewedBlob":"b".repeat(40),
        "body":"  do not forward automatically  "}})
}

fn close_request() -> Value {
    json!({"taskId":TASK,"id":"original","generation":"review-g","snapshotId":"s1",
        "currentSnapshotId":"s2","revision":"2"})
}

#[test]
fn r2526_capture_revision_is_task_local_and_cannot_wrap() {
    let s = OrchestrationStore::open_in_memory("review-g").unwrap();
    assert_eq!(ranges::next_revision(&s, TASK).unwrap(), 1);
    snapshot(&s, 3, "a.rs", None);
    assert_eq!(ranges::next_revision(&s, TASK).unwrap(), 4);
    assert_eq!(ranges::next_revision(&s, "other").unwrap(), 1);
    s.conn
        .execute("UPDATE review_snapshots SET revision=?1", [u32::MAX])
        .unwrap();
    assert!(ranges::next_revision(&s, TASK).is_err());
}

#[test]
fn r2526_preservation_keeps_other_files_separate_and_only_moves_unique_ranges() {
    let mut s = OrchestrationStore::open_in_memory("review-g").unwrap();
    seed(&mut s, true);
    for (id, line) in [("moving", 1), ("duplicate", 2)] {
        s.review_command(
            "review.annotate",
            &json!({"taskId":TASK,"snapshotId":"s1","id":id,
            "body":id,"startLine":line,"endLine":line}),
            "desktop-human",
            14,
        )
        .unwrap();
    }
    let other = snapshot(&s, 2, "b.rs", None);
    s.preserve_review_anchors(&other, 21).unwrap();
    assert_eq!(view(&s, "original")["status"], "sent");
    let next = snapshot(&s, 3, "a.rs", None);
    s.preserve_review_anchors(&next, 31).unwrap();
    let moved = view(&s, "moving");
    assert_eq!(moved["snapshotId"], "s3");
    assert_eq!(moved["status"], "draft");
    assert_eq!(moved["startLine"], 2);
    assert_eq!(view(&s, "duplicate")["status"], "outdated");
    assert_eq!(view(&s, "duplicate")["snapshotId"], "s1");
    let old = view(&s, "original");
    assert_eq!(old["status"], "outdated");
    assert_eq!(old["revision"], "2");
    assert_eq!(old["side"], "modified");
    assert_eq!(old["originalSnippet"], "prior\n");
    assert!(
        s.remap_reviews_to_snapshot("other", "s1", "s3", 34)
            .is_err()
    );
}

#[test]
fn r2527_resolve_is_bound_to_the_old_annotation_and_the_current_snapshot() {
    for sent in [true, false] {
        let mut s = setup(sent);
        let close = close_request();
        for (field, wrong) in [
            ("id", "other"),
            ("revision", "1"),
            ("snapshotId", "s2"),
            ("generation", "other"),
            ("taskId", "other"),
            ("currentSnapshotId", "s1"),
        ] {
            let mut bad = close.clone();
            bad[field] = json!(wrong);
            assert!(
                s.review_command("review.resolve", &bad, "desktop-human", 22)
                    .is_err(),
                "{field}"
            );
        }
        assert!(
            s.review_command("review.resolve", &close, "other", 22)
                .is_err()
        );
        s.review_command("review.resolve", &close, "desktop-human", 23)
            .unwrap();
        assert_eq!(view(&s, "original")["status"], "resolved");
        assert_eq!(view(&s, "original")["revision"], "3");
        assert!(
            s.review_command("review.resolve", &close, "desktop-human", 24)
                .is_err()
        );
        assert!(
            s.review_command("review.annotate", &move_request(), "desktop-human", 25)
                .is_err()
        );
        assert!(view(&s, "new").is_null());
    }
}

#[test]
fn r2527_rejects_foreign_run_snapshot_or_another_coordinator() {
    for sql in [
        "UPDATE runs SET coordinator_principal='other'",
        "INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,policy_version,state,created_at)
            VALUES('other','fixture','main','test','desktop-human','Claude Code','supervised.v1','active',1);
         INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
            VALUES('other','other','review','Claude Code','branch','{}','[]','ready',2,2);
         UPDATE review_snapshots SET task_id='other' WHERE snapshot_id='s2'",
    ]{
        let mut s=setup(true);
        s.conn.execute_batch(sql).unwrap();
        assert!(s.review_command("review.resolve",&close_request(),"desktop-human",22).is_err());
        assert!(s.review_command("review.annotate",&move_request(),"desktop-human",22).is_err());
        assert_eq!(view(&s,"original")["status"],"outdated");
        assert!(view(&s,"new").is_null());
    }
}

#[test]
fn r2528_reanchor_is_a_new_draft_and_preserves_the_original_batch() {
    let mut s = setup(true);
    let batch = |s: &OrchestrationStore| {
        s.conn
            .query_row(
                "SELECT batch_id FROM reviews WHERE id='original'",
                [],
                |r| r.get::<_, String>(0),
            )
            .unwrap()
    };
    let messages = |s: &OrchestrationStore| {
        s.conn
            .query_row("SELECT COUNT(*) FROM messages", [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    let before = batch(&s);
    let p = move_request();
    s.review_command("review.annotate", &p, "desktop-human", 22)
        .unwrap();
    assert_eq!(messages(&s), 1);
    assert_eq!(batch(&s), before);
    let old = view(&s, "original");
    let draft = view(&s, "new");
    assert_eq!(old["status"], "resolved");
    assert_eq!(old["snapshotId"], "s1");
    assert_eq!(draft["status"], "draft");
    assert_eq!(draft["snapshotId"], "s2");
    assert_eq!(draft["revision"], "1");
    assert_eq!(draft["filePath"], "a.rs");
    assert_eq!(draft["reviewedBlob"], p["reviewedBlob"]);
    assert_eq!(draft["body"], old["body"]);
    assert_eq!(
        s.conn
            .query_row(
                "SELECT COUNT(*) FROM review_snapshots WHERE viewed_blob IS NOT NULL",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
    assert!(
        s.review_command("review.annotate", &p, "desktop-human", 23)
            .is_err()
    );
    for id in ["original", "new"] {
        let send = json!({"taskId":TASK,"snapshotId":"s2","ids":[id]});
        assert_eq!(
            s.review_command("review.send", &send, "desktop-human", 24)
                .is_ok(),
            id == "new"
        );
    }
    assert_eq!(messages(&s), 2);
    assert_eq!(batch(&s), before);
    assert_eq!(view(&s, "new")["status"], "sent");
    let fresh: String = s
        .conn
        .query_row("SELECT batch_id FROM reviews WHERE id='new'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_ne!(fresh, before);
}

#[test]
fn r2529_reanchor_rejects_coordinate_aliases_stale_versions_and_ambiguous_history() {
    let mut s = setup(false);
    let p = move_request();
    for pointer in [
        "/snapshotId",
        "/generation",
        "/taskId",
        "/baseBlob",
        "/reviewedBlob",
        "/filePath",
        "/reanchor/id",
        "/reanchor/revision",
        "/reanchor/snapshotId",
        "/reanchor/filePath",
        "/reanchor/baseBlob",
        "/reanchor/reviewedBlob",
        "/reanchor/body",
    ] {
        let mut bad = p.clone();
        *bad.pointer_mut(pointer).unwrap() = json!("different");
        assert!(
            s.review_command("review.annotate", &bad, "desktop-human", 22)
                .is_err(),
            "{pointer}"
        );
    }
    for (start, end) in [(0, 2), (5, 3), (7, 7), (6, 7), (3, i64::MAX)] {
        let mut bad = p.clone();
        bad["startLine"] = json!(start);
        bad["endLine"] = json!(end);
        assert!(
            s.review_command("review.annotate", &bad, "desktop-human", 22)
                .is_err()
        );
    }
    for sql in [
        "UPDATE runs SET state='archived'",
        "UPDATE runs SET state='frozen'",
        "UPDATE reviews SET side='base'",
        "UPDATE reviews SET start_line=1",
        "UPDATE review_snapshots SET repo_root='/other' WHERE snapshot_id='s2'",
        "UPDATE review_snapshots SET task_id='other' WHERE snapshot_id='s1'",
        "UPDATE review_snapshots SET revision=1 WHERE snapshot_id='s2'",
        "UPDATE review_snapshots SET diff_lines_json=json_insert(diff_lines_json,'$[#]',json_extract(diff_lines_json,'$[1]')) WHERE snapshot_id='s2'",
        "CREATE TRIGGER reject_resolution BEFORE UPDATE ON reviews WHEN NEW.state='resolved' BEGIN SELECT RAISE(ABORT,'blocked'); END;",
    ] {
        let mut other = setup(false);
        other.conn.execute_batch(sql).unwrap();
        let result = other.review_command("review.annotate", &p, "desktop-human", 23);
        assert!(result.is_err(), "{sql}");
        assert!(view(&other, "new").is_null());
    }
    assert_eq!(view(&s, "original")["status"], "outdated");
    assert!(view(&s, "new").is_null());
    snapshot(&s, 3, "a.rs", None);
    assert!(
        s.review_command("review.annotate", &p, "desktop-human", 24)
            .is_err()
    );
    assert!(
        s.review_command("review.resolve", &close_request(), "desktop-human", 24)
            .is_err()
    );
}

#[test]
fn r2529_distinct_owned_attempts_share_a_repository_but_not_ambiguous_owners() {
    let mut s = setup(false);
    for (id, attempt) in [("s1", 1), ("s2", 2)] {
        s.conn.execute(
             "INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,state,created_at)
              VALUES(?1,'task',?2,'Claude Code','local','wt-'||?1,'grant-'||?1,'settled',1)",params![id,attempt]).unwrap();
        s.conn.execute(
             "INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,owner_dispatch_id,created_at)
              VALUES('wt-'||?1,'run','task','/repo','/checkout/'||?1,'branch',?2,?1,3)",params![id,"f".repeat(40)]).unwrap();
        s.conn
            .execute(
                "UPDATE review_snapshots SET repo_root='/checkout/'||?1 WHERE snapshot_id=?1",
                [id],
            )
            .unwrap();
    }
    assert!(ranges::same_file(&s, TASK, "s1", "s2").unwrap());
    s.conn.execute("INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,owner_dispatch_id,created_at)
              SELECT 'ambiguous',run_id,task_id,repo_root,worktree_path,branch,base_commit,owner_dispatch_id,created_at
              FROM worktrees WHERE id='wt-s2'",[]).unwrap();
    assert!(
        s.review_command("review.annotate", &move_request(), "desktop-human", 24)
            .is_err()
    );
    s.conn
        .execute("DELETE FROM worktrees WHERE id='ambiguous'", [])
        .unwrap();
    s.review_command("review.annotate", &move_request(), "desktop-human", 25)
        .unwrap();
    assert_eq!(view(&s, "new")["status"], "draft");
}

#[test]
fn r2529_historical_unmapped_rows_and_confirmed_rename_need_an_explicit_selection() {
    let mut s = OrchestrationStore::open_in_memory("review-g").unwrap();
    seed(&mut s, true);
    snapshot(&s, 2, "renamed.rs", Some("a.rs"));
    let old = view(&s, "original");
    assert_eq!(old["status"], "outdated");
    assert_eq!(old["revision"], "1");
    let mut p = move_request();
    p["filePath"] = json!("renamed.rs");
    p["reanchor"]["revision"] = json!("1");
    // The user selects the second occurrence, not the first equal line.
    p["startLine"] = json!(6);
    p["endLine"] = json!(6);
    s.review_command("review.annotate", &p, "desktop-human", 25)
        .unwrap();
    assert_eq!(view(&s, "new")["startLine"], 6);
    assert_eq!(view(&s, "new")["filePath"], "renamed.rs");
}

#[test]
fn r2530_primary_owner_idempotency_and_discard_do_not_reopen_the_old_batch() {
    use crate::orchestration::{
        contract::{AuthenticatedPrincipal, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest},
        service::OrchestrationService,
        store::now_ms,
    };
    let svc = OrchestrationService::open_in_memory("review-g").unwrap();
    {
        let mut s = svc.store_guard().unwrap();
        seed(&mut s, true);
        let next = snapshot(&s, 2, "a.rs", None);
        s.preserve_review_anchors(&next, 21).unwrap();
    }
    let call = |label: &str, id: &str, cmd: &str, params: Value| {
        svc.execute(
            &AuthenticatedPrincipal::desktop_human(label, now_ms()),
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                request_id: id.into(),
                command: cmd.into(),
                params,
            },
        )
    };
    let p = move_request();
    assert!(!call("secondary", "close", "review.resolve", close_request()).ok);
    assert!(!call("secondary", "move", "review.annotate", p.clone()).ok);
    let first = call("main", "move", "review.annotate", p.clone());
    assert!(first.ok, "{first:?}");
    assert_eq!(first.result, Some(json!({"taskId":TASK})));
    assert!(call("main", "move", "review.annotate", p.clone()).ok);
    assert!(!call("main", "move2", "review.annotate", p.clone()).ok);
    assert!(
        call(
            "main",
            "discard",
            "review.discard",
            json!({"taskId":TASK,"snapshotId":"s2","id":"new"})
        )
        .ok
    );
    assert!(call("main", "move", "review.annotate", p.clone()).ok);
    let mut second = p.clone();
    second["id"] = json!("newer");
    assert!(!call("main", "move3", "review.annotate", second).ok);
    svc.on_vault_locked(now_ms()).unwrap();
    assert!(!call("main", "move", "review.annotate", p).ok);
    let s = svc.store_guard().unwrap();
    assert!(view(&s, "new").is_null());
    assert!(view(&s, "newer").is_null());
    assert_eq!(view(&s, "original")["status"], "resolved");
}
