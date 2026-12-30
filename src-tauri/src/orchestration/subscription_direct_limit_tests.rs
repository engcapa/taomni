//! Exact scope creation and withdrawal using the production subscription
//! and budget paths, real SQLite transactions and disposable signed fixtures.
use super::*;
use crate::orchestration::budget_scope::personal_limit;
#[path = "subscription_expired_limit_tests.rs"]
mod expired;
#[path = "subscription_restricted_renewal_tests.rs"]
mod restricted;
type Response = Result<Value, OrchestrationError>;
const POLICY: &str = "budget.direct.limit.v1";

fn disjoint(n: usize) -> (Data, String) {
    let (d, id, other) = seed(n);
    update(&d, 7 * n);
    d.install(&other.prior);
    (d, id)
}

fn issue(d: &Data, operation: Value) -> Response {
    call(
        &d.owner,
        json!({"type":"independentLimit","operation":operation}),
    )
}

fn participant(d: &Data) -> Value {
    let card = compare(d);
    let who = row(&card, "claude-code");
    let report = who["reports"].as_array().unwrap().last().unwrap();
    json!({"accountAlias":who["accountAlias"],"provider":who["provider"],"planId":who["planId"],
        "issuerAlias":who["issuerAlias"],"revision":report["revision"],"endMs":report["endMs"]})
}

fn start(d: &Data, withdraw: bool) -> Value {
    let mut operation = begin_read(d);
    let user = participant(d);
    operation["change"] = if withdraw {
        json!({"type":"withdraw"})
    } else {
        json!({"type":"set","limitNano":"45","resetAtMs":user["endMs"].as_i64().unwrap()-60_000})
    };
    operation["participant"] = user;
    operation
}

fn advance_limit(page: &Value) -> Value {
    json!({"type":"advance","ticket":page["ticket"],"checked":page["checked"]})
}

fn preview_limit(d: &Data, operation: Value) -> Response {
    let mut view = issue(d, operation)?;
    for _ in 0..64 {
        if view["status"] != "scanning" {
            break;
        }
        assert!(view.get("review").is_none() && view.get("participant").is_none());
        view = issue(d, advance_limit(&view))?;
    }
    assert_eq!(view["status"], "review");
    Ok(view)
}

fn accept_limit(view: &Value) -> Value {
    json!({"type":"confirm","ticket":view["ticket"],"review":view["review"],
        "participant":view["participant"],"action":view["action"],"limitNano":view["limitNano"],
        "resetAtMs":view["resetAtMs"],"confirmed":true,"preserveRun":true})
}

fn apply_new(d: &Data) -> Value {
    let preview = preview_limit(d, start(d, false)).unwrap();
    issue(d, accept_limit(&preview)).unwrap()
}

fn exact(d: &Data, response: &Value) -> String {
    build_budget_scope_key(
        "verified-a",
        "claude-code",
        "local",
        &d.run,
        response["resetAtMs"].as_i64(),
    )
}

fn mutation(d: &Data, sql: &str) {
    d.owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch(sql)
        .unwrap();
}

fn counts(d: &Data) -> (i64, i64, i64) {
    d.owner.store_guard().unwrap().conn.query_row(
        "SELECT (SELECT COUNT(*) FROM budget_reservations WHERE scope_key GLOB 'acct:*' AND state='policy'),
         (SELECT COUNT(*) FROM settings WHERE key GLOB 'budget.direct.limit.v1.*'),
         (SELECT COUNT(*) FROM audit_log WHERE policy=?1)",[POLICY],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))
    ).unwrap()
}

#[test]
fn r656_add_only_the_chosen_future_cap_and_withdraw_only_its_unused_original() {
    let (d, id) = disjoint(1);
    let before = status(&d);
    let preview = preview_limit(&d, start(&d, false)).unwrap();
    assert_eq!(preview["action"], "set");
    assert_eq!(counts(&d), (0, 0, 0));
    let operation = accept_limit(&preview);
    let created = issue(&d, operation.clone()).unwrap();
    assert_eq!(created["status"], "applied");
    assert_eq!(created["review"], preview["review"]);
    assert!(issue(&d, operation).is_err());
    assert_eq!(counts(&d), (1, 1, 1));
    let scope = exact(&d, &created);
    {
        let mut store = d.owner.store_guard().unwrap();
        let state = store.query_budget_status(&scope).unwrap();
        assert_eq!(state.limit_nano, "45");
        // Other callers still see the historic fence and cannot roll
        // this policy as if it had originally paid for these turns.
        assert!(store.budget_scope_has_unresolved_actor(&scope).unwrap());
        assert_eq!(state.reserved_nano, "0");
        assert_eq!(state.settled_nano, "0");
        assert_eq!(state.unknown_nano, "0");
        assert_eq!(state.reset_at_ms, created["resetAtMs"].as_i64());
        assert!(
            store
                .matching_budget_scopes(Some(&d.run), "Claude Code", "local", None)
                .unwrap()
                .contains(&scope)
        );
        for (run, agent) in [("other", "Claude Code"), (d.run.as_str(), "Codex")] {
            assert!(
                !store
                    .matching_budget_scopes(Some(run), agent, "local", None)
                    .unwrap()
                    .contains(&scope)
            );
        }
        assert!(
            store
                .reserve_budget_turn(&d.scope, &id, "no-bypass", Some(1), true, now_ms())
                .is_err()
        );
    }
    assert_eq!(status(&d), before);
    assert_eq!(row(&compare(&d), "claude-code")["state"], "running");
    assert!(preview_limit(&d, start(&d, false)).is_err());
    let preview = preview_limit(&d, start(&d, true)).unwrap();
    assert_eq!(preview["action"], "withdraw");
    assert_eq!(preview["limitNano"], "45");
    let remove = accept_limit(&preview);
    let receipt = issue(&d, remove.clone()).unwrap();
    assert_eq!(receipt["action"], "withdraw");
    assert_ne!(receipt["operationId"], created["operationId"]);
    assert!(issue(&d, remove).is_err());
    assert_eq!(counts(&d), (0, 0, 2));
    assert_eq!(status(&d), before);
    assert_eq!(row(&compare(&d), "claude-code")["state"], "missing");
    let s = d.owner.store_guard().unwrap();
    let raw: String = s
        .conn
        .query_row(
            "SELECT group_concat(data) FROM (
        SELECT result AS data FROM audit_log WHERE policy=?1
        UNION ALL SELECT projection_json FROM events WHERE event_type='budget.independent_limit')",
            [POLICY],
            |r| r.get(0),
        )
        .unwrap();
    for forbidden in [
        "verified-a",
        "verified-b",
        "proof-",
        "acct:",
        "signatureHex",
    ] {
        for message in [created.to_string(), receipt.to_string(), raw.clone()] {
            assert!(!message.contains(forbidden));
        }
    }
}

#[test]
fn r656_existing_account_budgets_and_read_only_tickets_are_never_write_authority() {
    let (d, _, _, _) = data(1);
    let card = compare(&d);
    assert!(preview_limit(&d, start(&d, false)).is_err());
    assert!(preview_limit(&d, start(&d, true)).is_err());
    let mut wrong = accept_limit(&json!({"ticket":card["ticket"],"review":"a".repeat(64),
        "action":"withdraw","limitNano":"45","resetAtMs":300,"participant":participant(&d)}));
    wrong["ticket"] = card["ticket"].clone();
    assert!(issue(&d, wrong).is_err());
    assert_eq!(counts(&d), (1, 0, 0));
}

#[test]
fn r656_independent_amount_dates_account_and_scope_require_exact_personal_approval() {
    let (d, _) = disjoint(1);
    let draft = start(&d, false);
    for amount in ["0", "01", "-1", "1.2", "1234567890123456789", "1e10"] {
        let mut bad = draft.clone();
        bad["change"]["limitNano"] = json!(amount);
        assert!(issue(&d, bad).is_err());
    }
    for reset in [
        now_ms(),
        draft["participant"]["endMs"].as_i64().unwrap() + 1,
    ] {
        let mut bad = draft.clone();
        bad["change"]["resetAtMs"] = json!(reset);
        assert!(issue(&d, bad).is_err());
    }
    for key in ["runId", "scopeKey", "renewalReview"] {
        let mut bad = draft.clone();
        bad[key] = json!("unexpected");
        assert!(preview_limit(&d, bad).is_err());
    }
    let expected = preview_limit(&d, draft.clone()).unwrap();
    let yes = accept_limit(&expected);
    for (key, other) in [
        ("confirmed", json!(false)),
        ("preserveRun", json!(false)),
        ("action", json!("withdraw")),
        ("resetAtMs", json!(200)),
        ("limitNano", json!("46")),
        ("review", json!("f".repeat(64))),
        ("ticket", json!("other")),
    ] {
        let mut bad = yes.clone();
        bad[key] = other;
        assert!(issue(&d, bad).is_err());
    }
    for key in [
        "accountAlias",
        "provider",
        "planId",
        "issuerAlias",
        "revision",
    ] {
        let mut bad = yes.clone();
        bad["participant"][key] = json!("replaced");
        assert!(issue(&d, bad).is_err());
    }
    assert_eq!(counts(&d), (0, 0, 0));
    assert!(issue(&d, yes).is_ok());
}

#[test]
fn r656_new_policy_review_never_crosses_windows_or_survives_vault_relock_or_replacement() {
    let (d, _) = disjoint(1);
    let draft = start(&d, false);
    let epoch = d.owner.capture_request_epoch(COMMAND).unwrap();
    let act = |value: &Value| request(json!({"type":"independentLimit","operation":value}));
    assert!(execute(&d.owner, "detached", epoch, act(&draft)).is_err());
    let old = preview_limit(&d, draft.clone()).unwrap();
    let new = preview_limit(&d, draft).unwrap();
    assert!(issue(&d, accept_limit(&old)).is_err());
    assert!(execute(&d.owner, "mobile", epoch, act(&accept_limit(&new))).is_err());
    d.owner.on_vault_locked(now_ms()).unwrap();
    assert!(execute(&d.owner, "main", epoch, act(&accept_limit(&new))).is_err());
    assert_eq!(counts(&d), (0, 0, 0));
}

#[test]
fn r656_cancelled_or_superseded_progress_never_mutates_a_large_run() {
    let (d, _) = disjoint(20);
    let start = start(&d, false);
    let first = issue(&d, start.clone()).unwrap();
    let next = advance_limit(&first);
    let second = issue(&d, next.clone()).unwrap();
    assert_eq!(second["status"], "scanning");
    assert_eq!(second["checked"], 16);
    assert!(issue(&d, next).is_err());
    assert!(issue(&d, json!({"type":"cancel","ticket":first["ticket"]})).is_ok());
    assert!(issue(&d, advance_limit(&second)).is_err());
    let ready = preview_limit(&d, start).unwrap();
    assert_eq!(ready["checked"], 21);
    assert!(issue(&d, json!({"type":"cancel","ticket":ready["ticket"]})).is_ok());
    assert!(issue(&d, accept_limit(&ready)).is_err());
    assert_eq!(counts(&d), (0, 0, 0));
}

#[test]
fn r656_original_issuer_and_signed_revision_are_checked_again_even_at_equal_total() {
    for reason in ["issuer", "report", "paid", "login", "second"] {
        let (d, id) = disjoint(1);
        let approved = accept_limit(&preview_limit(&d, start(&d, false)).unwrap());
        match reason {
            "issuer" => d.f.pin(true),
            "report" => {
                let mut changed = d.next.clone();
                changed["revision"] = json!(2);
                d.install(&changed)
            }
            "paid" => invoice(&d.owner, &d.f, &id, 2, 7),
            "login" => mutation(
                &d,
                "DELETE FROM settings WHERE key GLOB 'provider.witness.v1.*'",
            ),
            "second" => {
                let scope =
                    build_budget_scope_key("verified-a", "claude-code", "local", "*", Some(200));
                d.owner
                    .store_guard()
                    .unwrap()
                    .set_budget_policy(&scope, 900, Some(200), 101)
                    .unwrap();
            }
            _ => unreachable!(),
        }
        assert!(issue(&d, approved.clone()).is_err(), "{reason}");
        assert!(issue(&d, approved).is_err());
        assert_eq!(counts(&d), (i64::from(reason == "second"), 0, 0));
    }
}

#[test]
fn r656_an_ordinary_same_value_edit_permanently_retires_personal_withdrawal_even_in_one_tick() {
    let (d, _) = disjoint(1);
    let created = apply_new(&d);
    let scope = exact(&d, &created);
    let old = accept_limit(&preview_limit(&d, start(&d, true)).unwrap());
    {
        let mut s = d.owner.store_guard().unwrap();
        let now: i64 = s
            .conn
            .query_row(
                "SELECT updated_at FROM settings WHERE key=?1",
                [personal_limit(&scope)],
                |r| r.get(0),
            )
            .unwrap();
        s.set_budget_policy(&scope, 45, created["resetAtMs"].as_i64(), now)
            .unwrap();
    }
    assert!(issue(&d, old).is_err());
    assert!(preview_limit(&d, start(&d, true)).is_err());
    assert_eq!(counts(&d), (1, 0, 1));
    unchanged(&d);
}

#[test]
fn r656_an_account_hold_uncertainty_or_an_untrusted_audit_prevents_withdrawal() {
    for reason in [
        "new turn",
        "missing audit",
        "duplicate audit",
        "exit after issuance",
        "marker",
        "blocked",
    ] {
        let (d, id) = disjoint(1);
        let created = apply_new(&d);
        let scope = exact(&d, &created);
        let before = accept_limit(&preview_limit(&d, start(&d, true)).unwrap());
        match reason{
            "new turn"=>{
                let mut s=d.owner.store_guard().unwrap();
                s.reserve_budget_turn(&scope,&id,"future",Some(10),true,now_ms()).unwrap();
            }
            "exit after issuance"=>mutation(&d, "UPDATE fenced_dispatch_exits SET confirmed_at_ms=9223372036854775807"),
            "missing audit"=>mutation(&d,"DELETE FROM audit_log WHERE policy='budget.direct.limit.v1'"),
            "duplicate audit"=>mutation(&d,"INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
              SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE policy='budget.direct.limit.v1'"),
            "marker"=>mutation(&d,"UPDATE settings SET value_json='{}' WHERE key GLOB 'budget.direct.limit.v1.*'"),
            "blocked"=>{
                d.owner.store_guard().unwrap().conn.execute("INSERT INTO budget_blocks VALUES('example',?1,?2,'hold',100)",
                    params![d.run,scope]).unwrap();
            }
            _=>unreachable!()
        }
        assert!(issue(&d, before).is_err(), "{reason}");
        assert!(preview_limit(&d, start(&d, true)).is_err());
        assert_eq!(counts(&d).0, 1);
    }
}

#[test]
fn r656_audit_event_or_policy_failure_rolls_back_creation_and_withdrawal() {
    let (d, _) = disjoint(1);
    for withdraw in [false, true] {
        let expected = if withdraw { (1, 1, 1) } else { (0, 0, 0) };
        for (table, action) in [
            ("events", "INSERT"),
            ("audit_log", "INSERT"),
            (
                "budget_reservations",
                if withdraw { "DELETE" } else { "INSERT" },
            ),
            ("settings", if withdraw { "DELETE" } else { "INSERT" }),
        ] {
            let op = accept_limit(&preview_limit(&d, start(&d, withdraw)).unwrap());
            mutation(
                &d,
                &format!(
                    "CREATE TRIGGER fail_personal BEFORE {action} ON {table} BEGIN SELECT RAISE(ABORT,'failed'); END;"
                ),
            );
            assert!(issue(&d, op.clone()).is_err());
            mutation(&d, "DROP TRIGGER fail_personal");
            assert!(issue(&d, op).is_err());
            assert_eq!(counts(&d), expected);
            unchanged(&d);
        }
        let op = accept_limit(&preview_limit(&d, start(&d, withdraw)).unwrap());
        assert!(issue(&d, op).is_ok());
    }
    assert_eq!(counts(&d), (0, 0, 2));
}

#[test]
fn r656_backup_retains_the_actual_ceiling_without_carrying_the_owner_removal_marker() {
    let (d, _) = disjoint(1);
    let created = apply_new(&d);
    let scope = exact(&d, &created);
    let dest = d._folder.path().join("detached-cap.db");
    d.owner
        .store_guard()
        .unwrap()
        .backup_to_path(&dest)
        .unwrap();
    let copy = rusqlite::Connection::open(&dest).unwrap();
    assert_eq!(
        copy.query_row(
            "SELECT COUNT(*) FROM settings WHERE key GLOB 'budget.direct.limit.v1.*'",
            [],
            |r| r.get::<_, u32>(0)
        )
        .unwrap(),
        0
    );
    assert_eq!(
        copy.query_row(
            "SELECT limit_nano FROM budget_reservations WHERE scope_key=?1 AND state='policy'",
            [scope],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "45"
    );
    assert_eq!(counts(&d), (1, 1, 1));
    assert!(
        issue(
            &d,
            accept_limit(&preview_limit(&d, start(&d, true)).unwrap())
        )
        .is_ok()
    );
}
