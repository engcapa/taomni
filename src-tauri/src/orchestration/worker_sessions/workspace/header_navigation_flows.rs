//! Synthetic protocol frames and the real receipt writer. The hosted-only
//! scenarios below cover the language process and matched UDS client.
use super::*;

fn enabled(recipe: Recipe) -> bool {
    if !recipe.available() {
        assert!(recipe.require(recipe.scope(), FILE).is_err());
        return false;
    }
    true
}

fn navigation(sub: &str, id: &str, command: Value) -> Value {
    json!({"type":"headerNavigation","navigation":{"subscriptionId":sub,"operationId":id,"command":command}})
}
fn context(sub: &str, id: &str, choice: &Value) -> Value {
    navigation(sub, id, json!({"type":"review","selection":choice}))
}
fn view(sub: &str, id: &str, review: &Value) -> Value {
    navigation(
        sub,
        id,
        json!({"type":"show","selection":review["target"]["selection"],
        "publicLine":true,"ownerOnly":true,"ticket":review["ticket"],"proof":review["proof"]}),
    )
}
fn tick(sub: &str, id: &str, display: &Value, action: &str) -> Value {
    navigation(
        sub,
        id,
        json!({"type":action,"ticket":display["ticket"],"proof":display["proof"]}),
    )
}

fn start_op(f: &Fixture, sub: &str, recipe: Recipe, n: usize) -> Arc<sessions::Operation> {
    let preview = if n == 1 {
        f.command(request(sub, inspect(recipe))).unwrap()
    } else {
        f.command(set(sub, inspect_set(recipe, n))).unwrap()
    };
    let review = f
        .owner
        .worker_sessions
        .take_for(
            f.lease.dispatch_id.as_deref().unwrap(),
            &f.task,
            preview["review"].as_str().unwrap(),
            f.owner.vault_epoch(),
            COMMAND,
        )
        .unwrap();
    let input = review.input().ok().unwrap();
    if n == 1 {
        input
            .confirm_pair(
                sub,
                preview["target"]["header"]["manifestDigest"]
                    .as_str()
                    .unwrap(),
            )
            .unwrap();
    } else {
        let accepted = confirm(&preview);
        let approved = accepted["reviewedHeaders"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| {
                (
                    m["ordinal"].as_u64().unwrap() as usize,
                    m["parent"].as_u64().unwrap() as usize,
                    m["bytes"].as_u64().unwrap(),
                    m["sha256"].as_str().unwrap(),
                )
            })
            .collect::<Vec<_>>();
        input
            .confirm_headers(sub, accepted["manifestDigest"].as_str().unwrap(), &approved)
            .unwrap();
    }
    let op = sessions::Operation::new(review).unwrap();
    op.start(&f.owner).unwrap();
    op
}

fn synthetic(f: &Fixture, sub: &str, n: usize) -> (String, Value) {
    let op = start_op(f, sub, Recipe::CppReferences, n);
    let input = op.approval.input().ok().unwrap();
    let source = input.bytes(f.owner.vault_epoch()).unwrap();
    let query = input.query.as_ref().unwrap();
    let reported = |name: &str, line: u32, column: u32| {
        json!({"uri":format!("file:///review/{name}"),
        "range":{"start":{"line":line,"character":column},"end":{"line":line,"character":column+5}}})
    };
    let symbol = reported("math.hpp", 1, 11);
    let main = reported("source.cpp", 1, 20);
    let other = reported("source.cpp", 1, 30);
    let answer = if n == 1 {
        let (name, header) = input.header_bytes(&source).unwrap().unwrap();
        let list = json!([main, other, symbol]);
        query.parse_pair(
            input.recipe,
            &source,
            (&name, &header),
            &symbol,
            Some(&list),
            input.digest(),
        )
    } else {
        let headers = input.group_bytes(&source).unwrap();
        let line = "inline int step0() { return total(); }";
        let middle = reported("bridge.hpp", 2, line.find("total").unwrap() as u32);
        let list = json!([main, other, symbol, middle]);
        query.parse_headers(
            input.recipe,
            &source,
            &headers,
            &symbol,
            Some(&list),
            input.digest(),
        )
    }
    .unwrap();
    let report = answer.response(input, &op.id).unwrap();
    let before = choice(&report, "definition", n, 0);
    assert!(f.command(context(sub, &op.id, &before)).is_err());
    op.publish(sessions::Projection::Language(answer)).unwrap();
    (op.id.clone(), report)
}

fn choice(report: &Value, kind: &str, ordinal: usize, index: usize) -> Value {
    let multiple = report["view"] == "publicHeaders";
    let point = match kind {
        "origin" => &report["query"]["position"],
        "definition" if multiple => &report["headerDefinition"]["range"]["start"],
        "definition" => &report["headerDefinition"]["start"],
        "reference" if ordinal == 0 => &report["references"]["source"][index - 1]["start"],
        "reference" if multiple => {
            &report["references"]["headers"][ordinal - 1][index - 1]["start"]
        }
        _ => &report["references"]["header"][index - 1]["start"],
    };
    let sha = if ordinal == 0 {
        &report["sha256"]
    } else if multiple {
        &report["headerDigests"][ordinal - 1]
    } else {
        &report["headerSha256"]
    };
    json!({"kind":kind,"view":report["view"],"identifier":"total","ordinal":ordinal,"occurrence":index,
        "line":point["line"],"character":point["character"],"sha256":sha})
}

fn show(f: &Fixture, sub: &str, id: &str, location: Value, expected: &str) -> Value {
    let preview = f.command(context(sub, id, &location)).unwrap();
    assert_eq!(preview["target"]["selection"], location);
    assert_eq!(preview["status"], "review");
    assert_eq!(preview["target"]["runId"], json!(f.lease.run_id));
    assert_eq!(preview["operationId"], id);
    assert_eq!(preview["subscriptionId"], sub);
    assert!(preview.get("text").is_none());
    for private in [
        "#include",
        "return total",
        "inline int",
        "/review",
        "/tmp",
        "src/",
        "unselected",
    ] {
        assert!(!preview.to_string().contains(private));
    }
    let approve = view(sub, id, &preview);
    let visible = f.command(approve.clone()).unwrap();
    assert_eq!(visible["text"], expected);
    assert_eq!(visible["status"], "visible");
    assert_ne!(visible["ticket"], preview["ticket"]);
    assert_eq!(visible["proof"], preview["proof"]);
    assert!(f.command(approve).is_err());
    let current = f.command(tick(sub, id, &visible, "current")).unwrap();
    assert_eq!(current["status"], "current");
    assert_eq!(current["expiresAtMs"], visible["expiresAtMs"]);
    assert!(current.get("text").is_none());
    visible
}

#[tokio::test]
async fn r1006_owner_navigates_a_precise_use_and_definition_without_changing_any_worker_projection()
{
    let recipe = Recipe::CppReferences;
    if !enabled(recipe) {
        return;
    }
    for n in [1, 2, 8] {
        let (f, sub) = if n == 1 {
            fixture(recipe)
        } else {
            project(recipe, n)
        };
        let verified = f.owner.subscribe("main").unwrap();
        assert_eq!(verified.settings["headerNavigation"], true);
        let (id, report) = synthetic(&f, &sub, n);
        let src = "int main() { return total() + total(); }";
        let mut goals = vec![
            (choice(&report, "origin", 0, 0), src),
            (choice(&report, "reference", 0, 2), src),
            (
                choice(&report, "definition", n, 0),
                "inline int total() { return 7; }",
            ),
        ];
        if n > 1 {
            goals.push((
                choice(&report, "reference", 1, 1),
                "inline int step0() { return total(); }",
            ));
        }
        for (entry, line) in goals {
            assert!(
                f.command(context(&verified.subscription_id, &id, &entry))
                    .is_err()
            );
            let visible = show(&f, &sub, &id, entry, line);
            let close = tick(&sub, &id, &visible, "dismiss");
            assert_eq!(f.command(close.clone()).unwrap()["status"], "dismissed");
            assert!(f.command(close).is_err());
        }
        let visible = show(&f, &sub, &id, choice(&report, "origin", 0, 0), src);
        assert!(
            !f.invoke(
                json!({"action":"lsp.references","operationId":id,"view":"headerNavigation"})
            )
            .ok
        );
        let claim = json!({"action":"lsp.references","operationId":id,"view":report["view"]});
        assert_eq!(f.invoke(claim.clone()).result.unwrap(), report);
        assert!(!f.invoke(claim).ok);
        assert!(f.command(tick(&sub, &id, &visible, "current")).is_err());
        assert!(
            f.command(context(&sub, &id, &choice(&report, "origin", 0, 0)))
                .is_err()
        );
        let rows = history(&f);
        assert_eq!(rows[0]["state"], "consumed");
        assert!(!rows.to_string().contains("total"));
        let count:i64=f.owner.store_guard().unwrap().conn.query_row(
            "SELECT COUNT(*) FROM audit_log WHERE actor='desktop:main' AND policy='worker.language.owner-line.v1'
             AND decision='confirmed' AND result='prepared' AND operation_id LIKE ?1",
            [format!("{id}.line.%")],|r|r.get(0)).unwrap();
        assert_eq!(count, if n == 1 { 4 } else { 5 });
    }
}

#[tokio::test]
async fn r1006_no_foreign_selection_permission_endpoint_or_old_ticket_can_approve_the_display() {
    let recipe = Recipe::CppReferences;
    if !enabled(recipe) {
        return;
    }
    let (f, sub) = project(recipe, 3);
    let (id, report) = synthetic(&f, &sub, 3);
    let selected = choice(&report, "reference", 0, 1);
    let inspect = context(&sub, &id, &selected);
    assert!(
        sessions::execute_workspace(f.owner.clone(), "other", f.request(inspect.clone()))
            .await
            .is_err()
    );
    assert!(
        f.request(inspect.clone())
            .apply(&f.owner, f.owner.vault_epoch())
            .is_err()
    );
    let mut not_reported = selected.clone();
    not_reported["character"] = json!(30);
    assert!(f.command(context(&sub, &id, &not_reported)).is_err());
    let review = f.command(inspect.clone()).unwrap();
    let other = f.owner.subscribe("main").unwrap().subscription_id;
    assert!(f.command(view(&other, &id, &review)).is_err());
    assert!(f.command(tick(&other, &id, &review, "dismiss")).is_err());
    f.command(tick(&sub, &id, &review, "dismiss")).unwrap();
    assert!(f.command(view(&sub, &id, &review)).is_err());
    for (key, change) in [
        ("ownerOnly", json!(false)),
        ("publicLine", json!(false)),
        ("proof", json!("0".repeat(64))),
        ("selection", choice(&report, "reference", 0, 2)),
        ("selection", choice(&report, "definition", 3, 0)),
    ] {
        let review = f.command(inspect.clone()).unwrap();
        let original = view(&sub, &id, &review);
        let mut bad = original.clone();
        bad["navigation"]["command"][key] = change;
        assert!(f.command(bad).is_err(), "{key}");
        assert!(f.command(original).is_err(), "{key}");
    }
    assert_eq!(history(&f)[0]["state"], "ready");
    let count: i64 = f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE policy='worker.language.owner-line.v1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn r1006_changes_to_any_member_subscription_receipt_or_lease_retire_the_live_selection() {
    let recipe = Recipe::CppReferences;
    if !enabled(recipe) {
        return;
    }
    for mode in [
        "source",
        "middle",
        "definition",
        "vault",
        "change",
        "lease",
        "audit",
        "restart",
        "cancel",
        "ready",
    ] {
        let (f, sub) = project(recipe, 3);
        let (id, report) = synthetic(&f, &sub, 3);
        let focus = choice(&report, "definition", 3, 0);
        let grant = f.command(context(&sub, &id, &focus)).unwrap();
        let live = if matches!(mode, "source" | "vault" | "lease" | "ready" | "audit") {
            Some(f.command(view(&sub, &id, &grant)).unwrap())
        } else {
            None
        };
        match mode {
            "source" => change(&f.tree.join(FILE), MAIN),
            "middle" => {
                let path = f.tree.join(BRIDGE);
                let original = fs::read_to_string(&path).unwrap();
                change(&path, &original);
            }
            "definition" => change(&f.tree.join(SECOND), HEADER),
            "vault" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
            }
            "change" => assert!(f.owner.unsubscribe(&sub)),
            "lease" => {
                assert_eq!(
                    f.owner
                        .leases
                        .revoke_for_dispatch(f.lease.dispatch_id.as_deref().unwrap()),
                    1
                );
            }
            "audit" => {
                f.owner
                    .store_guard()
                    .unwrap()
                    .conn
                    .execute(
                        "UPDATE audit_log SET decision='withdrawn' WHERE operation_id=?1",
                        [&id],
                    )
                    .unwrap();
            }
            "restart" | "ready" => {
                sessions::recover(&f.owner.store_guard().unwrap().conn, now_ms()).unwrap()
            }
            _ => {
                f.command(json!({"type":"cancel","operationId":id}))
                    .unwrap();
            }
        }
        assert!(f.command(view(&sub, &id, &grant)).is_err(), "{mode}");
        if let Some(display) = live {
            assert!(
                f.command(tick(&sub, &id, &display, "current")).is_err(),
                "{mode}"
            );
        }
        assert!(f.command(context(&sub, &id, &focus)).is_err(), "{mode}");
    }
}

#[path = "header_navigation_hosted.rs"]
mod hosted;

#[tokio::test]
async fn r1006_ready_receipt_and_audit_commit_are_required_and_events_carry_only_the_view() {
    let recipe = Recipe::CppReferences;
    if !enabled(recipe) {
        return;
    }
    let (f, sub) = project(recipe, 2);
    let (id, report) = synthetic(&f, &sub, 2);
    let focus = choice(&report, "definition", 2, 0);
    let grant = f.command(context(&sub, &id, &focus)).unwrap();
    {
        let store = f.owner.store_guard().unwrap();
        let events = store.events_since("g", 0, 200).unwrap();
        let progress = events
            .iter()
            .filter(|e| {
                e.event_type == "domain.session.operation" && e.projection["operationId"] == id
            })
            .collect::<Vec<_>>();
        assert_eq!(progress.len(), 2);
        for (event, state) in progress.into_iter().zip(["reading", "ready"]) {
            assert_eq!(
                event.projection,
                json!({"action":"lsp.references","operationId":id,"view":"publicHeaders","state":state})
            );
        }
        store
            .conn
            .execute_batch(
                "CREATE TEMP TRIGGER no_owner_line BEFORE INSERT ON audit_log
             WHEN NEW.policy='worker.language.owner-line.v1'
             BEGIN SELECT RAISE(ABORT, 'synthetic owner receipt failure'); END;",
            )
            .unwrap();
    }
    let show = view(&sub, &id, &grant);
    assert!(f.command(show.clone()).is_err());
    f.owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch("DROP TRIGGER no_owner_line")
        .unwrap();
    assert!(f.command(show).is_err());
    let claim = json!({"action":"lsp.references","operationId":id,"view":"publicHeaders"});
    assert_eq!(f.invoke(claim).result.unwrap(), report);

    let (f, sub) = project(recipe, 2);
    let (id, report) = synthetic(&f, &sub, 2);
    {
        let store = f.owner.store_guard().unwrap();
        store
            .conn
            .execute(
                "UPDATE worker_session_receipts SET state='reading' WHERE operation_id=?1",
                [&id],
            )
            .unwrap();
        store
            .conn
            .execute(
                "UPDATE audit_log SET result='reading' WHERE operation_id=?1",
                [&id],
            )
            .unwrap();
        store
            .conn
            .execute(
                "UPDATE workspace_jobs SET exit_code=NULL WHERE operation_id=?1",
                [&id],
            )
            .unwrap();
    }
    assert!(
        f.command(context(&sub, &id, &choice(&report, "origin", 0, 0)))
            .is_err()
    );
}
