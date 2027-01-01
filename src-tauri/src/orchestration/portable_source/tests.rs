//! Exercise the real plan, decision, dispatch, review and promotion writers.
//! The repository pins and worktree records are local in-memory metadata. No
//! Git, filesystem checkout, worker connection or provider process is used.
use super::*;
use crate::orchestration::{
    contract::{
        AuthenticatedPrincipal, ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest, WorkerDoneParams,
        WorkerOutcome,
    },
    scheduler::ClaimedDispatch,
    service::OrchestrationService,
    store::now_ms,
};

fn owner(svc: &OrchestrationService, command: &str, params: Value) -> Value {
    let response = svc.execute(
        &AuthenticatedPrincipal::desktop_human("main", now_ms()),
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: uuid::Uuid::new_v4().to_string(),
            command: command.into(),
            params,
        },
    );
    assert!(response.ok, "{command}: {response:?}");
    response.result.unwrap()
}

fn send(svc: &OrchestrationService, source: &str, count: usize) {
    let snapshot = {
        let store = svc.store_guard().unwrap();
        let mut tasks = store.list_tasks_json(None).unwrap();
        store.project_reviews(&mut tasks).unwrap();
        tasks
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["id"] == source)
            .unwrap()["review"]["id"]
            .clone()
    };
    let ids = (0..count)
        .map(|_| uuid::Uuid::new_v4().to_string())
        .collect::<Vec<_>>();
    for id in &ids {
        owner(
            svc,
            "review.annotate",
            json!({"id":id,"taskId":source,"snapshotId":snapshot,
            "startLine":1,"endLine":1,"body":"private approval comment"}),
        );
    }
    owner(
        svc,
        "review.send",
        json!({"taskId":source,"snapshotId":snapshot,"ids":ids}),
    );
}

fn start(svc: &OrchestrationService, phase: &str) -> ClaimedDispatch {
    let claim = svc.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
    svc.commit(|s|{
        let changed=s.conn.execute(
            "INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,owner_dispatch_id,created_at)
             SELECT 'wt-'||?1,t.run_id,t.id,r.pinned_repo_root,'/virtual/'||?1,
                    'taomni/'||t.branch||'/'||substr(?1,1,12),r.pinned_base_commit,?1,?2
             FROM tasks t JOIN runs r ON r.id=t.run_id WHERE t.id=?3 AND json_extract(t.spec_json,'$.phase')=?4",
            params![claim.dispatch_id,now_ms(),claim.task_id,phase]).unwrap();
        assert_eq!(changed,1);
        s.mark_dispatch_active(&claim.dispatch_id,now_ms())
    }).unwrap();
    claim
}

fn finish(svc: &OrchestrationService, claim: &ClaimedDispatch) {
    svc.commit(|s|{
        let revision:i64=s.conn.query_row("SELECT revision FROM tasks WHERE id=?1",[&claim.task_id],|r|r.get(0)).unwrap();
        s.worker_done(&WorkerDoneParams{task_id:claim.task_id.clone(),dispatch_id:claim.dispatch_id.clone(),
            revision:revision.to_string(),outcome:WorkerOutcome::Succeeded,evidence_refs:vec![]},now_ms())?;
        let now=now_ms();
        let changed=s.conn.execute(
            "INSERT INTO worktree_artifacts(worktree_id,task_id,dispatch_id,artifact_ref,tree_oid,
              preserved_at_ms,completeness,skipped_json,status_fingerprint)
             SELECT id,task_id,?1,'refs/taomni/artifacts/'||task_id||'/'||?1,?2,?3,'complete','[]',?4
             FROM worktrees WHERE owner_dispatch_id=?1",
            params![claim.dispatch_id,"b".repeat(40),now,"c".repeat(64)]).unwrap();
        assert_eq!(changed,1);
        s.conn.execute("INSERT INTO settings(key,value_json,updated_at)
                        VALUES ('artifact.retire.v1.owned.wt-'||?1,?2,?3)",
            params![claim.dispatch_id,json!({"scope":"d".repeat(64)}).to_string(),now]).unwrap();
        s.confirm_stop(&claim.dispatch_id,now_ms())
    }).unwrap();
}

pub(in crate::orchestration) fn fixture(
    lead: &str,
    write: bool,
    batches: usize,
) -> (OrchestrationService, String, String, String) {
    let svc = OrchestrationService::open_in_memory("portable-g").unwrap();
    let project = format!("virtual-{}", uuid::Uuid::new_v4());
    let plan = owner(
        &svc,
        "run.plan",
        json!({"projectId":project,"baseRef":"main","leadAgent":lead,
        "objective":"private task objective","requestedScope":["worktree:read","worktree:write"]}),
    );
    let run = plan["runId"].as_str().unwrap().to_string();
    let scope = if write {
        json!(["worktree:read", "worktree:write"])
    } else {
        json!(["worktree:read"])
    };
    owner(
        &svc,
        "run.approve",
        json!({"runId":run,"decision":"approve","approvedScope":scope,
        "expectedProjectId":project,"expectedBaseRef":"main"}),
    );
    svc.commit(|s|{
        let oid="a".repeat(40);
        s.conn.execute("UPDATE runs SET pinned_repo_root='/synthetic/repository',pinned_base_commit=?1 WHERE id=?2",
            params![oid,run]).unwrap();
        s.conn.execute("UPDATE tasks SET spec_json=json_set(spec_json,'$.pinnedBaseCommit',?1) WHERE run_id=?2",
            params![oid,run]).unwrap();
        s.conn.execute("UPDATE events SET projection_json=json_set(projection_json,'$.pinnedBaseCommit',?1)
            WHERE event_type='run.approved' AND run_id=?2",params![oid,run]).unwrap();
        Ok(())
    }).unwrap();
    let analysis = start(&svc, "analyze");
    assert_eq!(analysis.task_id, plan["taskId"]);
    finish(&svc, &analysis);
    let source = start(&svc, "implement");
    for _ in 0..batches {
        send(&svc, &source.task_id, 1);
    }
    finish(&svc, &source);
    let target = start(&svc, "verify");
    (svc, run, source.task_id, target.task_id)
}

#[test]
fn r2516_original_three_phases_and_narrowed_approval_project_only_fixed_facts() {
    for (lead, write, decision) in [
        ("Claude Code", false, "planReadApproved"),
        ("ACP · Gemini", true, "planChangeApproved"),
    ] {
        let (svc, run, source, target) = fixture(lead, write, 1);
        let store = svc.store_guard().unwrap();
        let view = collect(&store, &run, &source, &target, now_ms()).unwrap();
        assert_eq!(view.task, item("task", "task", "implementToVerify", 4));
        assert_eq!(view.decision, item("decision", "decision", decision, 3));
        assert_eq!(
            view.summary,
            Some(item("summary", "summary", "artifactPreserved", 2))
        );
        assert_eq!(
            view.recent,
            vec![item("recent1", "message", "reviewSent:1", 1)]
        );
        assert_eq!(view.earlier, 0);
        assert!(hex_id(&view.fingerprint, 64));
        assert_eq!(
            collect(&store, &run, &source, &target, now_ms()).unwrap(),
            view
        );
        assert!(collect(&store, &run, &target, &source, now_ms()).is_err());
        assert!(collect(&store, "other", &source, &target, now_ms()).is_err());
        assert!(collect(&store, &run, &source, &source, now_ms()).is_err());
        let wire = json!([view.task, view.decision, view.summary, view.recent]).to_string();
        for raw in [
            "private",
            "synthetic",
            "plan.json",
            &run,
            &source,
            &target,
            &view.fingerprint,
        ] {
            assert!(!wire.contains(raw));
        }
    }
}

fn changes(store: &OrchestrationStore, sql: &str, check: impl FnOnce()) {
    store.conn.execute_batch("SAVEPOINT mutate").unwrap();
    assert!(store.conn.execute(sql, []).unwrap() > 0, "{sql}");
    check();
    store
        .conn
        .execute_batch("ROLLBACK TO mutate; RELEASE mutate")
        .unwrap();
}

#[test]
fn r2517_rejects_approval_scope_grant_and_dispatch_drift() {
    let (svc, run, source, target) = fixture("Claude Code", false, 0);
    let store = svc.store_guard().unwrap();
    let read = || collect(&store, &run, &source, &target, now_ms());
    let initial = read().unwrap();
    for sql in [
        "UPDATE idempotency_keys SET principal_id='desktop:other:desktop-human' WHERE command='run.plan'",
        "UPDATE idempotency_keys SET args_hash='other' WHERE command='run.approve'",
        "UPDATE events SET projection_json=json_set(projection_json,'$.approvedBy','other') WHERE event_type='run.approved'",
        "UPDATE tasks SET spec_json=json_set(spec_json,'$.approvedAtMs',0) WHERE agent_id='Codex'",
        "UPDATE tasks SET requested_scope_json='[]' WHERE agent_id='Codex'",
        "UPDATE grants SET actions_json='[]' WHERE dispatch_id IN(SELECT id FROM dispatches WHERE state='active')",
        "UPDATE grants SET revoked_at=created_at WHERE dispatch_id IN(SELECT id FROM dispatches WHERE state='active')",
        "UPDATE grants SET labels_json='[\"public\"]'",
        "UPDATE grants SET destinations_json='[]'",
        "UPDATE dispatches SET state='starting' WHERE state='active'",
        "UPDATE dispatches SET outcome='failed' WHERE state='settled'",
        "UPDATE dispatches SET slot_held=1 WHERE state='settled'",
        "UPDATE events SET projection_json='{}' WHERE event_type='dispatch.settled'",
        "DELETE FROM events WHERE event_type='task.ready' AND json_extract(projection_json,'$.unlockedBy') IS NOT NULL",
        "DELETE FROM task_deps WHERE task_id IN(SELECT id FROM tasks WHERE agent_id='Codex')",
    ] {
        changes(&store, sql, || assert!(read().is_err(), "{sql}"));
    }
    changes(
        &store,
        "UPDATE grants SET epoch=epoch+1 WHERE dispatch_id IN(SELECT id FROM dispatches WHERE state='active')",
        || assert_ne!(read().unwrap().fingerprint, initial.fingerprint),
    );
    assert_eq!(read().unwrap(), initial);
}

#[test]
fn r2518_requires_exact_complete_managed_worktree_and_separate_publication_evidence() {
    let (svc, run, source, target) = fixture("Claude Code", true, 0);
    let store = svc.store_guard().unwrap();
    let read = || collect(&store, &run, &source, &target, now_ms());
    let initial = read().unwrap();
    for sql in [
        "UPDATE worktrees SET quarantined=1 WHERE branch LIKE '%/implement/%'",
        "UPDATE worktrees SET owner_dispatch_id='other' WHERE branch LIKE '%/verify/%'",
        "UPDATE worktrees SET base_commit='wrong' WHERE branch LIKE '%/implement/%'",
        "UPDATE worktrees SET repo_root='/different' WHERE branch LIKE '%/verify/%'",
        "UPDATE worktree_artifacts SET artifact_ref='refs/taomni/artifacts/other'",
        "UPDATE worktree_artifacts SET skipped_json='[\".env\"]'",
        "UPDATE worktree_artifacts SET completeness='partial'",
        "UPDATE worktree_artifacts SET tree_oid='bad'",
        "UPDATE settings SET updated_at=0 WHERE key GLOB 'artifact.retire.v1.owned.*'",
    ] {
        changes(&store, sql, || assert!(read().is_err(), "{sql}"));
    }
    changes(
        &store,
        "DELETE FROM settings WHERE key GLOB 'artifact.retire.v1.owned.*'",
        || {
            let old = read().unwrap();
            assert_eq!(old.task, initial.task);
            assert_eq!(old.decision, initial.decision);
            assert_eq!(old.summary, None);
            assert_ne!(old.fingerprint, initial.fingerprint);
        },
    );
}

#[test]
fn r2519_counts_only_proven_batches_and_their_original_followup() {
    let (svc, run, source, target) = fixture("Claude Code", false, 1);
    send(&svc, &source, 2);
    let store = svc.store_guard().unwrap();
    let read = || collect(&store, &run, &source, &target, now_ms()).unwrap();
    let view = read();
    assert_eq!(
        view.recent,
        vec![
            item("recent1", "message", "reviewSent:2", 1),
            item("recent2", "message", "reviewSent:1", 1)
        ]
    );
    changes(&store, "UPDATE reviews SET state='resolved'", || {
        assert_eq!(read(), view)
    });
    for sql in [
        "DELETE FROM revision_origins",
        "UPDATE reviews SET state='outdated' WHERE rowid=(SELECT MAX(rowid) FROM reviews)",
        "UPDATE reviews SET snapshot_id='other' WHERE rowid=(SELECT MAX(rowid) FROM reviews)",
        "UPDATE messages SET payload_ref=json_set(payload_ref,'$.ids[1]',json_extract(payload_ref,'$.ids[0]'))
             WHERE json_array_length(payload_ref,'$.ids')=2",
        "UPDATE messages SET sender_principal='worker:other' WHERE json_array_length(payload_ref,'$.ids')=2",
    ]{
        changes(&store,sql,||{
            let changed=read();
            assert_eq!(changed.recent,vec![item("recent1","message","reviewSent:1",1)],"{sql}");
            assert_ne!(changed.fingerprint,view.fingerprint);
        });
    }
    changes(
        &store,
        "DELETE FROM idempotency_keys WHERE command='review.send'",
        || assert!(read().recent.is_empty()),
    );
}

#[test]
fn r2520_newest_32_confirmed_batches_count_and_bind_older_ones() {
    let (svc, run, source, target) = fixture("Claude Code", false, 33);
    send(&svc, &source, 2);
    let store = svc.store_guard().unwrap();
    let read = || collect(&store, &run, &source, &target, now_ms()).unwrap();
    let view = read();
    assert_eq!(view.recent.len(), 32);
    assert_eq!(
        view.recent[0],
        item("recent1", "message", "reviewSent:2", 1)
    );
    assert_eq!(
        view.recent[31],
        item("recent32", "message", "reviewSent:1", 1)
    );
    assert_eq!(view.earlier, 2);
    changes(
        &store,
        "UPDATE reviews SET state='outdated' WHERE rowid=(SELECT MIN(rowid) FROM reviews)",
        || {
            let changed = read();
            assert_eq!(changed.recent, view.recent);
            assert_eq!(changed.earlier, 1);
            assert_ne!(changed.fingerprint, view.fingerprint);
        },
    );
}
