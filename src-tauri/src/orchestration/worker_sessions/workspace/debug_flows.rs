//! The local tests exercise the writer and lease with synthetic checkout
//! metadata. They never spawn a process, invoke GDB or touch a real repository.
use super::super::{DEBUG, debug, debug_available};
use super::*;
use sessions::{Access, Operation, Projection};

const NAME: &str = "sum.public.c";
const PUBLIC: &str = "int main(void) {\n    int total = 21;\n    int scale = 2;\n    total *= scale;\n    return 0;\n}\n";

fn configured() -> bool {
    if !debug_available() {
        assert!(!sessions::configured(DEBUG));
        assert!(sessions::single_plan("Codex", &[DEBUG.to_owned()]).is_err());
        return false;
    }
    true
}

fn create_source(f: &Fixture) {
    use std::io::Write;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    // A group-writable checkout is deliberately ineligible even under umask 0002.
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut source = options.open(f.tree.join(NAME)).unwrap();
    source.write_all(PUBLIC.as_bytes()).unwrap();
}

fn fixture() -> (Fixture, String) {
    let f = Fixture::new(Scope::Debug);
    let handle = f.owner.subscribe("main").unwrap();
    assert_eq!(handle.settings["debugCStep"], true);
    create_source(&f);
    (f, handle.subscription_id)
}

fn sample(sub: &str, cmd: Value) -> Value {
    json!({"type":"debugSample","sample":{"subscriptionId":sub,"command":cmd}})
}
fn inspect() -> Value {
    json!({"type":"inspect","relativePath":NAME,"line":4,"variable":"total"})
}
fn review(f: &Fixture, sub: &str) -> Value {
    let view = f.command(sample(sub, inspect())).unwrap();
    assert_eq!(view["status"], "review");
    assert_eq!(view["subscriptionId"], sub);
    let target = &view["target"];
    assert_eq!(
        target["operations"],
        json!([
            "dap.start",
            "dap.breakpoints",
            "dap.variables",
            "dap.evaluate",
            "dap.step"
        ])
    );
    assert_eq!(target["debugger"], "gdb-15");
    assert_eq!(target["source"]["relativePath"], NAME);
    assert_eq!(target["source"]["bytes"], PUBLIC.len());
    assert_eq!(target["source"]["head"], BASE);
    assert_eq!(target["variable"], "total");
    assert_eq!(target["localCount"], 2);
    assert_eq!(target["line"], 4);
    assert_eq!(target["nextLine"], 5);
    for private in [
        "return 0;",
        "scale",
        "int main",
        "/tmp/",
        "/review/",
        "before",
        "after",
    ] {
        assert!(!view.to_string().contains(private), "{private}");
    }
    json!({"type":"start","review":view["review"],"targetDigest":target["targetDigest"],
        "sha256":target["source"]["sha256"],"variable":target["variable"],"line":target["line"],
        "publicSource":true,"compileAndRun":true,"breakAndStep":true,"inspectLocals":true,
        "evaluateVariable":true,"releaseValues":true})
}

fn begin(f: &Fixture, sub: &str) -> Arc<Operation> {
    let cmd = review(f, sub);
    let action: debug::Request =
        serde_json::from_value(sample(sub, cmd.clone())["sample"].take()).unwrap();
    let vault = f.owner.vault_epoch();
    let access = Access::load(
        &f.owner,
        &f.owner.store_guard().unwrap(),
        &f.task,
        f.lease.dispatch_id.as_deref().unwrap(),
        vault,
    )
    .unwrap();
    let mut starting = None;
    let result = action
        .apply(
            &f.owner,
            access,
            |_, _| panic!("already reviewed"),
            |op| starting = Some(op),
        )
        .unwrap();
    let op = starting.unwrap();
    assert_eq!(result["operationId"], op.id);
    assert_eq!(result["targetDigest"], cmd["targetDigest"]);
    assert_eq!(result["status"], "started");
    assert!(f.command(sample(sub, cmd)).is_err());
    assert!(op.ensure_current().is_ok());
    op
}

fn observation(op: &Operation) -> Projection {
    op.approval
        .debug_sample()
        .unwrap()
        .observed(&op.approval, (21, 42))
        .unwrap()
}
fn claim(id: &str) -> Value {
    json!({"action":DEBUG,"operationId":id})
}

#[test]
fn r921_debug_scope_is_distinct_from_execution_language_and_an_unbounded_evaluate_request() {
    assert!(Scope::Debug.workspace());
    assert!(!Scope::Debug.language());
    assert_eq!(Scope::Debug.command(), COMMAND);
    assert_eq!(Scope::Debug.destination(), "local:debug-step");
    assert!(sessions::restricted_action(DEBUG));
    assert!(sessions::single_plan("Codex", &[DEBUG.to_owned(), "dap.evaluate".into()]).is_err());
    assert!(sessions::single_plan("Codex", &[DEBUG.to_owned(), "workspace.build".into()]).is_err());
    for key in [
        "expression",
        "pid",
        "arguments",
        "remote",
        "shell",
        "launch",
        "disableIsolation",
        "env",
        "listen",
        "program",
        "source",
        "commands",
    ] {
        let mut cmd = inspect();
        cmd[key] = json!("unchecked");
        assert!(
            serde_json::from_value::<debug::Request>(sample("owner", cmd)["sample"].clone())
                .is_err()
        );
    }
    for kind in [
        "attach",
        "evaluate",
        "repl",
        "continue",
        "setVariable",
        "readMemory",
        "threads",
    ] {
        assert!(
            serde_json::from_value::<debug::Request>(
                sample("owner", json!({"type":kind}))["sample"].clone()
            )
            .is_err()
        );
    }
    configured();
}

#[tokio::test]
async fn r921_inspection_requires_public_owner_source_and_no_detached_substitution() {
    if !configured() {
        return;
    }
    let (f, sub) = fixture();
    let request = sample(&sub, inspect());
    assert!(
        sessions::execute_workspace(f.owner.clone(), "detached", f.request(request.clone()))
            .await
            .is_err()
    );
    assert!(
        f.request(request)
            .apply(&f.owner, f.owner.vault_epoch())
            .is_err()
    );
    assert!(f.command(sample("other", inspect())).is_err());
    assert!(f.inspect(Recipe::CObject).is_err());
    for path in [
        "sum.c",
        "../sum.public.c",
        "/sum.public.c",
        "secrets/sum.public.c",
        "sum.public.cpp",
    ] {
        let mut wrong = inspect();
        wrong["relativePath"] = json!(path);
        assert!(f.command(sample(&sub, wrong)).is_err());
    }
    let link = f.tree.join("link.public.c");
    fs::hard_link(f.tree.join(NAME), &link).unwrap();
    assert!(f.command(sample(&sub, inspect())).is_err());
    fs::remove_file(link).unwrap();
    let original = review(&f, &sub);
    assert!(
        f.command(json!({"type":"start","review":original["review"],"confirmed":true}))
            .is_err()
    );
    assert!(f.command(sample(&sub, original)).is_err());
    let decision = review(&f, &sub);
    let withdraw = sample(&sub, json!({"type":"withdraw","review":decision["review"]}));
    assert_eq!(f.command(withdraw.clone()).unwrap()["status"], "withdrawn");
    assert!(f.command(withdraw).is_err());
    assert!(f.command(sample(&sub, decision)).is_err());
    assert_eq!(
        f.command(sample(&sub, json!({"type":"status"}))).unwrap()["items"],
        json!([])
    );
}

#[tokio::test]
async fn r921_start_requires_explicit_permission_for_every_observation_and_an_exact_live_source() {
    if !configured() {
        return;
    }
    let (f, sub) = fixture();
    for (key, bad) in [
        ("compileAndRun", json!(false)),
        ("publicSource", json!(false)),
        ("inspectLocals", json!(false)),
        ("breakAndStep", json!(false)),
        ("evaluateVariable", json!(false)),
        ("releaseValues", json!(false)),
        ("targetDigest", json!("0".repeat(64))),
        ("sha256", json!("a".repeat(64))),
        ("variable", json!("scale")),
        ("line", json!(2)),
    ] {
        let original = review(&f, &sub);
        let mut changed = original.clone();
        changed[key] = bad;
        assert!(f.command(sample(&sub, changed)).is_err(), "{key}");
        assert!(f.command(sample(&sub, original)).is_err());
    }
    let old = review(&f, &sub);
    fs::rename(f.tree.join(NAME), f.tree.join("prior.c")).unwrap();
    create_source(&f);
    assert!(f.command(sample(&sub, old)).is_err());
    let old = review(&f, &sub);
    fs::write(&f.head, format!("{}\n", "c".repeat(40))).unwrap();
    assert!(f.command(sample(&sub, old)).is_err());
    assert_eq!(
        f.command(sample(&sub, json!({"type":"status"}))).unwrap()["items"],
        json!([])
    );
}

#[tokio::test]
async fn r921_one_projection_requires_the_bound_subscription_and_exact_lease_without_any_foreign_fields()
 {
    if !configured() {
        return;
    }
    let (f, sub) = fixture();
    let op = begin(&f, &sub);
    let query = claim(&op.id);
    let status = sample(&sub, json!({"type":"status"}));
    assert!(!f.invoke(query.clone()).ok);
    assert_eq!(
        f.command(status.clone()).unwrap()["current"]["state"],
        "reading"
    );
    assert!(
        op.publish(Projection::Process {
            recipe: Recipe::CObject,
            exit: 0
        })
        .is_err()
    );
    assert!(
        op.approval
            .debug_sample()
            .unwrap()
            .observed(&op.approval, (20, 42))
            .is_err()
    );
    op.publish(observation(&op)).unwrap();
    let other = f.owner.subscribe("main").unwrap().subscription_id;
    let view = f.command(sample(&other, json!({"type":"status"}))).unwrap();
    assert_eq!(view["current"], Value::Null);
    let expected = json!({"operationId":op.id,"action":DEBUG,"line":4,"nextLine":5,
        "variable":"total","before":21,"after":42});
    let live = f.command(status.clone()).unwrap();
    assert_eq!(live["current"]["sample"], expected);
    assert_eq!(live["items"][0]["state"], "ready");
    assert!(!live["items"].to_string().contains("total"));
    assert!(
        !f.invoke(json!({"operationId":op.id,"action":"dap.evaluate","expression":"total"}))
            .ok
    );
    assert!(
        !f.invoke(json!({"operationId":op.id,"action":DEBUG,"line":4}))
            .ok
    );
    assert_eq!(f.invoke(query.clone()).result.unwrap(), expected);
    assert!(!f.invoke(query).ok);
    let done = f.command(status).unwrap();
    assert_eq!(done["items"][0]["state"], "consumed");
    assert_eq!(done["current"], Value::Null);
    for hidden in [NAME, "total", "scale", "before", "after", "targetDigest"] {
        assert!(!done.to_string().contains(hidden));
    }
    let store = f.owner.store_guard().unwrap();
    let fields:(String,String,String)=store.conn.query_row(
        "SELECT r.state,a.policy,a.result FROM worker_session_receipts r JOIN audit_log a USING(operation_id) WHERE r.operation_id=?1",
        [&op.id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    assert_eq!(
        fields,
        (
            "consumed".into(),
            "worker.debug.c-step.v1".into(),
            "consumed".into()
        )
    );
}

#[tokio::test]
async fn r921_cancel_lock_subscription_loss_and_interruption_cannot_issue_a_late_step() {
    if !configured() {
        return;
    }
    for reason in [
        "stop",
        "source",
        "vault",
        "subscriber",
        "audit",
        "restart",
        "ready",
    ] {
        let (f, sub) = fixture();
        let op = begin(&f, &sub);
        let value = observation(&op);
        let stop = json!({"type":"stop","operationId":op.id});
        assert!(
            f.command(json!({"type":"cancel","operationId":op.id}))
                .is_err()
        );
        let other = f.owner.subscribe("main").unwrap().subscription_id;
        assert!(f.command(sample(&other, stop.clone())).is_err());
        if reason == "ready" || reason == "restart" {
            op.publish(observation(&op)).unwrap();
        }
        match reason {
            "subscriber" => assert!(f.owner.unsubscribe(&sub)),
            "source" => fs::write(f.tree.join(NAME), PUBLIC.replace("21", "22")).unwrap(),
            "vault" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
            }
            "audit" => {
                f.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute("DELETE FROM audit_log WHERE operation_id=?1", [&op.id])
                    .unwrap();
            }
            "restart" => {
                let store = f.owner.store_guard().unwrap();
                sessions::receipts::recover(&store.conn, now_ms()).unwrap();
                let retired:bool=store.conn.query_row(
                    "SELECT a.result='revoked' AND r.state='revoked' FROM worker_session_receipts r JOIN audit_log a USING(operation_id) WHERE r.operation_id=?1",
                    [&op.id],|r|r.get(0)).unwrap();
                assert!(retired);
            }
            _ => {
                let reply = f.command(sample(&sub, stop)).unwrap();
                assert_eq!(
                    reply["status"],
                    if reason == "ready" {
                        "revoked"
                    } else {
                        "cancelling"
                    }
                );
                assert!(op.stop.is_cancelled());
            }
        }
        assert!(op.ensure_current().is_err(), "{reason}");
        assert!(op.publish(value).is_err(), "{reason}");
        assert!(!f.invoke(claim(&op.id)).ok, "{reason}");
    }
}

#[path = "debug_hosted.rs"]
mod hosted;

#[path = "debug_steps_flows.rs"]
mod multistep;
