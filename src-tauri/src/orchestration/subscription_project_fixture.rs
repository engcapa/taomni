//! The production scheduler and local command chain under a disposable
//! test authority. Additional runs can share an exact login while using
//! distinct sessions, native turns, requests and signed receipt IDs.
use super::*;

pub(super) struct Paid {
    pub run: String,
    pub task: String,
    pub dispatch: String,
}

pub(super) fn contribute(d: &Data, project: &str, lead: &str, identity: &Value) -> Paid {
    let binding: Identity = serde_json::from_value(identity.clone()).unwrap();
    let id = uuid::Uuid::new_v4().simple().to_string();
    let session = format!("session-{id}");
    let native = format!("turn-{id}");
    let request = format!("request-{id}");
    let row = d
        .owner
        .commit(|s| {
            let (run, _) = s.create_run(
                "desktop-human",
                &CreateRunParams {
                    project_id: project.into(),
                    base_ref: "main".into(),
                    objective: "private objective".into(),
                    lead_agent: lead.into(),
                    policy_ref: None,
                },
                101,
            )?;
            let (task, _, _) = s.create_task(
                &CreateTaskParams {
                    run_id: run.clone(),
                    title: "private contribution".into(),
                    agent_id: "Claude Code".into(),
                    parent_task_id: None,
                    depends_on: vec![],
                    branch: None,
                    requested_scope: vec!["worktree:read".into()],
                    spec: json!({
                        "estimatedTurnNano":"20", "turnMode":"strict", "accountScope":"verified-a"
                    }),
                },
                102,
            )?;
            let claim = s.claim_next(103)?.unwrap();
            assert_eq!(claim.run_id, run);
            assert_eq!(claim.task_id, task);
            let dispatch = claim.dispatch_id;
            s.mark_dispatch_active(&dispatch, 104)?;
            s.bind_billing_identity(&dispatch, "claude-code", &session, Some(&binding), 104)?;
            s.conn
                .execute(
                    "INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,
             native_session_ref,workspace_identity,updated_at)
             VALUES('session-'||?1,?1,'claude-code','fixture','verified-a',?2,'worktree',104)",
                    params![dispatch, session],
                )
                .unwrap();
            s.record_reservation_request_link(
                &dispatch,
                "turn-1",
                Some("turn-1"),
                Some(&native),
                Some(&request),
                104,
            )?;
            s.fence_stopped_actor(&dispatch, Some(claim.epoch), &exit(false), 105)?;
            s.fence_stopped_actor(&dispatch, Some(claim.epoch), &exit(true), 106)?;
            Ok(Paid {
                run,
                task,
                dispatch,
            })
        })
        .unwrap();
    attest(d, &row.dispatch, identity);
    let mut bill = d.f.invoice(&row.dispatch);
    bill["identity"] = identity.clone();
    bill["nativeSession"] = json!(session);
    bill["nativeTurn"] = json!(native);
    bill["receiptId"] = json!(format!("receipt-{id}"));
    bill["subscription"] = json!({"planId":"monthly","coveredNano":"7"});
    bill["totalNano"] = json!("10");
    d.owner
        .commit(|s| {
            s.import_statement(
                &AuthenticatedPrincipal::desktop_human("main", 110),
                &json!({"statement":d.f.sign(trust::INVOICE_DOMAIN,&bill)}),
                false,
                110,
            )?;
            Ok(())
        })
        .unwrap();
    row
}

pub(super) fn seed_anchor(turns: usize) -> (Data, String) {
    let (d, dispatch) = funded_policy(false, true, Some("verified-a"), true);
    if turns > 1 {
        extend(&d, &dispatch, turns);
    }
    attest(&d, &dispatch, &d.f.identity());
    (d, dispatch)
}

pub(super) fn data(turns: usize, project: &str, lead: &str) -> (Data, Paid) {
    let (d, _) = seed_anchor(turns);
    let paid = contribute(&d, project, lead, &d.f.identity());
    update(&d, 7 * (turns + 1));
    assert_eq!(status(&d)["settledNano"], (10 * (turns + 1)).to_string());
    (d, paid)
}

pub(super) fn opening(d: &Data) -> Value {
    let mut request = run(d);
    request["type"] = json!("beginAccountProjects");
    request["allProjects"] = json!(true);
    request
}

pub(super) fn first(d: &Data) -> Value {
    let start = op(d, opening(d)).unwrap();
    assert_eq!(start["status"], "scanning", "{start}");
    for name in ["allProjects", "allRuns", "accountScope", "localPeriod"] {
        assert_eq!(start[name], true);
    }
    for name in ["boundary", "projects", "runs", "login"] {
        assert!(start.get(name).is_none());
    }
    start
}

pub(super) fn preview(d: &Data) -> Value {
    finish(d, first(d))
}

pub(super) fn approved(d: &Data, ready: &Value) -> Value {
    let mut request = confirmation(d, ready);
    request["inheritComposite"] = json!(true);
    let choice = &mut request["subscriptionBoundary"];
    choice["accountScope"] = json!(true);
    choice["allRuns"] = json!(true);
    choice["allProjects"] = json!(true);
    let offer = &ready["boundary"];
    let mut projects = Vec::new();
    for row in offer["projects"].as_array().unwrap() {
        projects.push(json!({
            "projectAlias":row["projectAlias"], "review":row["review"], "confirmed":true
        }));
    }
    let mut runs = Vec::new();
    for row in offer["runs"].as_array().unwrap() {
        runs.push(json!({
            "runId":row["runId"],"review":row["review"],"projectAlias":row["projectAlias"],
            "leadAgent":row["leadAgent"],"confirmed":true
        }));
    }
    choice["projectConsents"] = Value::Array(projects);
    choice["runConsents"] = Value::Array(runs);
    request
}

pub(super) fn decision(d: &Data) -> Value {
    approved(d, &preview(d))
}

pub(super) fn denied(d: &Data, request: Value) {
    if let Ok(progress) = op(d, request) {
        assert_eq!(progress["status"], "scanning", "{progress}");
        if let Ok(reply) = step(d, &progress) {
            assert_eq!(reply["status"], "absent", "{reply}");
            assert!(reply.get("boundary").is_none());
        }
    }
    preserved(d);
}

pub(super) fn preserved(d: &Data) {
    unchanged(d);
    let count:i64=d.owner.store_guard().unwrap().conn.query_row(
        "SELECT count(*) FROM audit_log WHERE policy IN ('billing.subscription.account-projects.v1',
        'billing.subscription.account-runs.v1','billing.subscription.account-rollover.v1')",[],|r|r.get(0)).unwrap();
    assert_eq!(count, 0);
}

pub(super) fn history(d: &Data) -> Value {
    let s = d.owner.store_guard().unwrap();
    let mut q = s
        .conn
        .prepare(
            "SELECT result FROM audit_log WHERE actor='desktop:main'
       AND policy='billing.subscription.account-projects.v1' AND decision='confirmed'",
        )
        .unwrap();
    let mut records = q.query([]).unwrap();
    let raw: String = records.next().unwrap().unwrap().get(0).unwrap();
    assert!(records.next().unwrap().is_none());
    serde_json::from_str(&raw).unwrap()
}
