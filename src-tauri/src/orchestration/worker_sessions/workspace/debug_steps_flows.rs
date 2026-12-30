//! Synthetic checkout and receipt tests. These never run a toolchain.
use super::*;

const FILE: &str = "int main(void) {\n    int total = 21;\n    int scale = 2;\n    total *= scale;\n    total -= 45;\n    total *= -7;\n    total %= 5;\n    return 0;\n}\n";
const POLICY: &str = "worker.debug.c-steps.v1";

fn fresh() -> (Fixture, String) {
    let (f, sub) = fixture();
    let another = f.owner.subscribe("main").unwrap();
    assert_eq!(another.settings["debugCSteps"], true);
    assert!(f.owner.unsubscribe(&another.subscription_id));
    fs::write(f.tree.join(NAME), FILE).unwrap();
    (f, sub)
}

fn request(n: u32) -> Value {
    json!({"type":"inspectSteps","relativePath":NAME,"line":4,"variable":"total","stepCount":n})
}

fn lines(n: u32) -> Vec<u32> {
    (4..=4 + n).collect()
}

fn approved(f: &Fixture, sub: &str, n: u32) -> Value {
    let response = f.command(sample(sub, request(n))).unwrap();
    let target = &response["target"];
    assert_eq!(response["status"], "review");
    assert_eq!(response["subscriptionId"], sub);
    assert_eq!(response["dispatchId"], json!(f.lease.dispatch_id));
    assert_eq!(response["runId"], json!(f.lease.run_id));
    assert_eq!(target["stepCount"], n);
    assert_eq!(target["stopLines"], json!(lines(n)));
    assert_eq!(target["view"], "debugSteps");
    assert_eq!(target["source"]["bytes"], FILE.len());
    for hidden in [
        "scale", "int main", "stops", "before", "after", "/review", "/tmp",
    ] {
        assert!(!response.to_string().contains(hidden));
    }
    json!({"type":"startSteps","approval":{
        "review":response["review"],"targetDigest":target["targetDigest"],"sha256":target["source"]["sha256"],
        "variable":"total","line":4,"publicSource":true,"compileAndRun":true,"breakAndStep":true,
        "inspectLocals":true,"evaluateVariable":true,"releaseValues":true},
        "batch":{"dispatchId":response["dispatchId"],"runId":response["runId"],"agentId":response["agentId"],
        "stepCount":n,"stopLines":lines(n),"releaseAllSteps":true}})
}

fn capture(f: &Fixture, sub: &str, cmd: &Value) -> sessions::Result<(Value, Arc<Operation>)> {
    let action: debug::Request =
        serde_json::from_value(sample(sub, cmd.clone())["sample"].take()).unwrap();
    let access = Access::load(
        &f.owner,
        &f.owner.store_guard().unwrap(),
        &f.task,
        f.lease.dispatch_id.as_deref().unwrap(),
        f.owner.vault_epoch(),
    )?;
    let mut held = None;
    let result = action.apply(
        &f.owner,
        access,
        |_, _| panic!("an inspection must not be implied"),
        |op| held = Some(op),
    )?;
    Ok((result, held.unwrap()))
}

fn reserve(f: &Fixture, sub: &str, n: u32) -> Arc<Operation> {
    let cmd = approved(f, sub, n);
    let (result, op) = capture(f, sub, &cmd).unwrap();
    assert_eq!(result["status"], "started");
    assert_eq!(result["targetDigest"], cmd["approval"]["targetDigest"]);
    assert_eq!(result["operationId"], op.id);
    assert_eq!(result["stepCount"], n);
    assert_eq!(result["view"], "debugSteps");
    assert_eq!(result["stopLines"], json!(lines(n)));
    assert!(capture(f, sub, &cmd).is_err());
    assert_eq!(op.approval.receipt_policy(), POLICY);
    assert!(op.ensure_current().is_ok());
    op
}

fn values(n: u32) -> Vec<i32> {
    vec![21, 42, -3, 21, 1][..=n as usize].to_vec()
}

fn projection(op: &Operation, n: u32) -> Projection {
    op.approval
        .debug_sample()
        .unwrap()
        .observed_series(&op.approval, values(n))
        .unwrap()
}

fn expected(id: &str, n: u32) -> Value {
    let stops = lines(n)
        .into_iter()
        .zip(values(n))
        .map(|(line, value)| json!({"line":line,"value":value}))
        .collect::<Vec<_>>();
    json!({"operationId":id,"view":"debugSteps","action":DEBUG,"variable":"total","stepCount":n,"stops":stops})
}

fn series(id: &str) -> Value {
    json!({"operationId":id,"view":"debugSteps","action":DEBUG})
}

fn status(sub: &str) -> Value {
    sample(sub, json!({"type":"status"}))
}

fn rotate(f: &Fixture) -> ProxyLease {
    assert_eq!(
        f.owner
            .leases
            .revoke_for_dispatch(f.lease.dispatch_id.as_deref().unwrap()),
        1
    );
    let old = &f.lease;
    f.owner
        .leases
        .issue(
            old.principal.clone(),
            old.role,
            "g",
            f.owner.instance_id(),
            old.run_id.clone(),
            old.dispatch_id.clone(),
            old.epoch,
            "cli",
            now_ms(),
        )
        .unwrap()
}

#[tokio::test]
async fn r996_batch_preview_rejects_missing_steps_and_never_lends_a_single_step_approval() {
    if !configured() {
        return;
    }
    let (f, sub) = fresh();
    for n in [0, 1, 5, 6, u32::MAX] {
        assert!(f.command(sample(&sub, request(n))).is_err());
    }
    assert!(
        sessions::execute_workspace(
            f.owner.clone(),
            "detached",
            f.request(sample(&sub, request(2)))
        )
        .await
        .is_err()
    );
    let single = f.command(sample(&sub, inspect())).unwrap();
    assert!(single["target"].get("view").is_none());
    let mut seen = std::collections::HashSet::new();
    seen.insert(
        single["target"]["targetDigest"]
            .as_str()
            .unwrap()
            .to_owned(),
    );
    for n in 2..=4 {
        let cmd = approved(&f, &sub, n);
        assert!(seen.insert(cmd["approval"]["targetDigest"].as_str().unwrap().to_owned()));
        let mut legacy = cmd["approval"].clone();
        legacy["type"] = json!("start");
        assert!(capture(&f, &sub, &legacy).is_err());
        assert!(capture(&f, &sub, &cmd).is_err());
    }
    let mut forged = approved(&f, &sub, 2);
    let single = f.command(sample(&sub, inspect())).unwrap();
    forged["approval"]["review"] = single["review"].clone();
    forged["approval"]["targetDigest"] = single["target"]["targetDigest"].clone();
    assert!(capture(&f, &sub, &forged).is_err());
    let original = approved(&f, &sub, 3);
    let withdrawn = sample(
        &sub,
        json!({"type":"withdraw","review":original["approval"]["review"]}),
    );
    assert_eq!(f.command(withdrawn.clone()).unwrap()["status"], "withdrawn");
    assert!(f.command(withdrawn).is_err());
    assert!(capture(&f, &sub, &original).is_err());
    assert_eq!(f.command(status(&sub)).unwrap()["items"], json!([]));
}

#[tokio::test]
async fn r996_every_step_recipient_and_permission_must_match_before_a_durable_start() {
    if !configured() {
        return;
    }
    let (f, sub) = fresh();
    for (at, bad) in [
        ("/approval/publicSource", json!(false)),
        ("/approval/compileAndRun", json!(false)),
        ("/approval/breakAndStep", json!(false)),
        ("/approval/inspectLocals", json!(false)),
        ("/approval/evaluateVariable", json!(false)),
        ("/approval/releaseValues", json!(false)),
        ("/approval/line", json!(5)),
        ("/approval/variable", json!("scale")),
        ("/approval/sha256", json!("f".repeat(64))),
        ("/approval/targetDigest", json!("1".repeat(64))),
        ("/batch/stepCount", json!(2)),
        ("/batch/stopLines", json!([4, 6, 5, 7])),
        ("/batch/stopLines", json!([4, 5, 6])),
        ("/batch/stopLines", json!([4, 5, 6, 6])),
        ("/batch/agentId", json!("other")),
        ("/batch/runId", json!("other")),
        ("/batch/dispatchId", json!("other")),
        ("/batch/releaseAllSteps", json!(false)),
    ] {
        let original = approved(&f, &sub, 3);
        let mut forged = original.clone();
        *forged.pointer_mut(at).unwrap() = bad;
        assert!(capture(&f, &sub, &forged).is_err(), "{at}");
        assert!(capture(&f, &sub, &original).is_err(), "{at}");
    }
    let cmd = approved(&f, &sub, 4);
    let other = f.owner.subscribe("main").unwrap().subscription_id;
    assert!(capture(&f, &other, &cmd).is_err());
    let cmd = approved(&f, &sub, 4);
    fs::write(f.tree.join(NAME), FILE.replace("%= 5", "%= 6")).unwrap();
    assert!(capture(&f, &sub, &cmd).is_err());
    assert_eq!(f.command(status(&sub)).unwrap()["items"], json!([]));
}

#[tokio::test]
async fn r996_batch_publication_checks_all_stops_and_requires_the_distinct_original_claim_once() {
    if !configured() {
        return;
    }
    for n in 2..=4 {
        let (f, sub) = fresh();
        let op = reserve(&f, &sub, n);
        let cmd = series(&op.id);
        assert!(!f.invoke(cmd.clone()).ok);
        let plan = op.approval.debug_sample().unwrap();
        assert!(plan.observed(&op.approval, (21, 42)).is_err());
        for bad in [
            values(n - 1),
            values(n).into_iter().rev().collect(),
            vec![21, 42, 0, 21, 1],
        ] {
            assert!(plan.observed_series(&op.approval, bad).is_err());
        }
        let current = f.command(status(&sub)).unwrap()["current"].clone();
        assert_eq!(current["view"], "debugSteps");
        assert_eq!(current["stopLines"], json!(lines(n)));
        assert!(current.get("sample").is_none());
        op.publish(projection(&op, n)).unwrap();
        let other = f.owner.subscribe("main").unwrap().subscription_id;
        assert_eq!(f.command(status(&other)).unwrap()["current"], Value::Null);
        let page = f.command(status(&sub)).unwrap();
        assert_eq!(page["current"]["sample"], expected(&op.id, n));
        for status in [
            json!({"action":"session.list"}),
            json!({"action":"session.get","operationId":op.id}),
        ] {
            let query = f.invoke(status).result.unwrap();
            let row = if query.get("items").is_some() {
                &query["items"][0]
            } else {
                &query
            };
            assert_eq!(row["view"], "debugSteps");
            assert_eq!(row["state"], "ready");
            assert!(row.get("stops").is_none());
            assert!(row.get("variable").is_none());
        }
        assert!(!f.invoke(claim(&op.id)).ok);
        let mut wrong = cmd.clone();
        wrong["stepCount"] = json!(n);
        assert!(!f.invoke(wrong).ok);
        assert_eq!(f.invoke(cmd.clone()).result.unwrap(), expected(&op.id, n));
        assert!(!f.invoke(cmd).ok);
        let closed = f.command(status(&sub)).unwrap();
        assert_eq!(closed["items"][0]["state"], "consumed");
        assert_eq!(closed["current"], Value::Null);
        for hidden in [NAME, "total", "scale", "stops", "targetDigest"] {
            assert!(!closed.to_string().contains(hidden));
        }
        let audit:bool=f.owner.store_guard().unwrap().conn.query_row(
            "SELECT COUNT(*)=1 FROM audit_log WHERE operation_id=?1 AND policy=?2 AND result='consumed'",
            params![op.id,POLICY],|r|r.get(0)).unwrap();
        assert!(audit);
    }
}

#[tokio::test]
async fn r996_older_claims_cross_receipts_and_cross_lease_results_never_supply_a_series() {
    if !configured() {
        return;
    }
    let (single, sub) = fixture();
    let old = begin(&single, &sub);
    assert!(
        old.approval
            .debug_sample()
            .unwrap()
            .observed_series(&old.approval, values(2))
            .is_err()
    );
    old.publish(observation(&old)).unwrap();
    assert!(!single.invoke(series(&old.id)).ok);
    assert!(single.invoke(claim(&old.id)).ok);
    let (first, sub) = fresh();
    let source = reserve(&first, &sub, 4);
    let (second, other) = fresh();
    let destination = reserve(&second, &other, 4);
    assert!(destination.publish(projection(&source, 4)).is_err());
    assert!(
        source
            .approval
            .debug_sample()
            .unwrap()
            .observed_series(&destination.approval, values(4))
            .is_err()
    );
    destination.publish(projection(&destination, 4)).unwrap();
    assert!(!first.invoke(series(&destination.id)).ok);
    let replacement = rotate(&second);
    assert!(!second.invoke(series(&destination.id)).ok);
    let mut restored = second;
    restored.lease = replacement;
    assert!(!restored.invoke(series(&destination.id)).ok);
}

#[tokio::test]
async fn r996_aggregate_authority_loss_before_or_after_publication_blocks_all_partial_delivery() {
    if !configured() {
        return;
    }
    for cause in [
        "cancel",
        "withdraw",
        "subscriber",
        "vault",
        "policy",
        "restart",
        "ready-restart",
        "source",
        "head",
        "lease",
    ] {
        let (f, sub) = fresh();
        let op = reserve(&f, &sub, 3);
        let withheld = projection(&op, 3);
        if !matches!(cause, "cancel" | "restart") {
            op.publish(projection(&op, 3)).unwrap();
        }
        match cause {
            "subscriber" => assert!(f.owner.unsubscribe(&sub)),
            "vault" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
            }
            "policy" => {
                f.owner.store_guard().unwrap().conn.execute(
                    "UPDATE audit_log SET policy='worker.debug.c-step.v1' WHERE operation_id=?1",[&op.id]).unwrap();
                assert!(f.command(status(&sub)).is_err());
            }
            "restart" | "ready-restart" => {
                let store = f.owner.store_guard().unwrap();
                sessions::receipts::recover(&store.conn, now_ms()).unwrap();
                sessions::receipts::recover(&store.conn, now_ms()).unwrap();
                let want = if cause == "restart" {
                    "interrupted"
                } else {
                    "revoked"
                };
                let state:bool=store.conn.query_row(
                    "SELECT r.state=?2 AND a.result=?2 AND a.policy=?3 FROM worker_session_receipts r
                     JOIN audit_log a USING(operation_id) WHERE operation_id=?1",params![op.id,want,POLICY],
                    |r|r.get(0)).unwrap();
                assert!(state);
            }
            "head" => fs::write(&f.head, format!("{}\n", "d".repeat(40))).unwrap(),
            "source" => {
                fs::rename(f.tree.join(NAME), f.tree.join("original.public.c")).unwrap();
                create_source(&f);
                fs::write(f.tree.join(NAME), FILE).unwrap();
            }
            "lease" => {
                rotate(&f);
            }
            _ => {
                let stop = json!({"type":"stop","operationId":op.id});
                let other = f.owner.subscribe("main").unwrap().subscription_id;
                assert!(f.command(sample(&other, stop.clone())).is_err());
                let result = f.command(sample(&sub, stop)).unwrap();
                assert_eq!(
                    result["status"],
                    if cause == "cancel" {
                        "cancelling"
                    } else {
                        "revoked"
                    }
                );
                assert!(op.stop.is_cancelled());
            }
        }
        assert!(op.ensure_current().is_err(), "{cause}");
        assert!(op.publish(withheld).is_err(), "{cause}");
        assert!(!f.invoke(series(&op.id)).ok, "{cause}");
        assert!(!f.invoke(claim(&op.id)).ok, "{cause}");
    }
}

#[path = "debug_steps_hosted.rs"]
mod hosted;
