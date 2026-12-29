//! Exercise the real private delivery file, two project records and
//! restart boundaries. The authority and provider sessions are fixtures.
//! No real provider is contacted and no process is started by this case.
use super::*;

fn reopen(d: &mut Data) {
    let dir = d.owner.data_dir().unwrap().to_path_buf();
    let old = std::mem::replace(
        &mut d.owner,
        OrchestrationService::open_in_memory("temporary").unwrap(),
    );
    drop(old);
    d.owner = OrchestrationService::open_persistent(&dir, "generation-a").unwrap();
}

fn inbox(d: &Data, op: Value) -> Value {
    call(&d.owner, json!({"type":"inbox","operation":op})).unwrap()
}

#[test]
#[ignore = "Hosted private-file verification with an isolated disposable profile"]
fn native_agent_project_budget_reopens_its_signed_history_without_reusing_a_ticket() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let (mut d, _) = fx::data(1, OTHER, "Codex");
    let initial = fx::decision(&d);
    let sources = inbox(&d, json!({"type":"sources"}));
    assert_eq!(sources["items"].as_array().unwrap().len(), 1);
    let source = &sources["items"][0];
    let alias = source["accountAlias"].as_str().unwrap();
    let root = d.owner.data_dir().unwrap().join("billing-inbox");
    crate::orchestration::store::snapshot::Directory::create(&root).unwrap();
    let file = root.join(format!("claude-code-{alias}.subscription.json"));
    let mut newer = d.next.clone();
    newer["revision"] = json!(2);
    newer["observedAtMs"] = json!(now_ms() - 1000);
    newer["issuedAtMs"] = json!(now_ms() - 500);
    let signed = d.f.sign(trust::SUBSCRIPTION_DOMAIN, &newer);
    crate::orchestration::provider_private::write_private_file(&file, signed.as_bytes()).unwrap();
    let review = inbox(&d, json!({"type":"review","sourceRef":source["sourceRef"]}));
    assert_eq!(review["status"], "review");
    let accepted = inbox(
        &d,
        json!({"type":"apply","sourceRef":source["sourceRef"],
        "review":review["review"],"confirmed":true}),
    );
    assert_eq!(accepted["status"], "applied");
    assert_eq!(accepted["recorded"]["revision"], "2");
    assert!(!d.send("main", "budget.set", initial).ok);
    let interrupted = fx::decision(&d);
    reopen(&mut d);
    assert!(!d.send("main", "budget.set", interrupted).ok);
    fx::preserved(&d);
    let next = fx::preview(&d);
    assert_eq!(
        next["boundary"]["accounts"][0]["reports"][1]["revision"],
        "2"
    );
    let decision = fx::approved(&d, &next);
    let approved = d.send("main", "budget.set", decision.clone());
    assert!(approved.ok, "{approved:?}");
    let receipt = approved.result.unwrap();
    assert_eq!(receipt["subscriptionRollover"]["projects"], 2);
    let audit = fx::history(&d);
    reopen(&mut d);
    assert_eq!(status(&d)["closedPeriods"][0], receipt["closedPeriods"][0]);
    assert_eq!(fx::history(&d), audit);
    assert!(!d.send("main", "budget.set", decision).ok);
    assert_eq!(std::fs::read_to_string(file).unwrap(), signed);
}
