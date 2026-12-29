use super::*;
use crate::orchestration::store::snapshot::Directory;
use std::path::{Path, PathBuf};

fn operation(owner: &OrchestrationService, operation: Value) -> Result<Value, OrchestrationError> {
    call(owner, json!({"type":"inbox","operation":operation}))
}

fn catalog(owner: &OrchestrationService) -> Value {
    let result = operation(owner, json!({"type":"sources"})).unwrap();
    assert_eq!(result["status"], "sources");
    result["items"].clone()
}

fn publish(path: &Path, raw: &str) {
    #[cfg(windows)]
    taomni_profile_locks::windows_private_files::write_private_atomic(
        path,
        raw.as_bytes(),
        path.exists(),
    )
    .unwrap();
    #[cfg(unix)]
    crate::orchestration::provider_private::write_private_file(path, raw.as_bytes()).unwrap();
}

struct Delivery {
    f: Fixture,
    owner: OrchestrationService,
    file: PathBuf,
    source: Value,
    bill: Value,
    _folder: tempfile::TempDir,
}

impl Delivery {
    fn new() -> Self {
        let f = Fixture::new();
        let (folder, owner, dispatch) = setup(&f, true);
        let entries = catalog(&owner);
        assert_eq!(entries.as_array().unwrap().len(), 1);
        let source = entries[0].clone();
        let alias = source["accountAlias"].as_str().unwrap();
        assert_eq!(alias.len(), 16);
        assert_eq!(source["provider"], "claude-code");
        assert_eq!(source["sourceRef"].as_str().unwrap().len(), 64);
        let file = owner
            .data_dir()
            .unwrap()
            .join("billing-inbox")
            .join(format!("claude-code-{alias}.subscription.json"));
        let mut bill = report(&f, &dispatch);
        bill["cycleEndMs"] = json!(now_ms() + 600000);
        Self {
            f,
            owner,
            file,
            source,
            bill,
            _folder: folder,
        }
    }
    fn write(&self, raw: &str) {
        let dir = self.file.parent().unwrap();
        if !dir.exists() {
            Directory::create(dir).unwrap();
        }
        publish(&self.file, raw);
    }
    fn install(&self, report: &Value) {
        self.write(&self.f.sign(trust::SUBSCRIPTION_DOMAIN, report));
    }
    fn check(&self) -> Result<Value, OrchestrationError> {
        operation(
            &self.owner,
            json!({"type":"review","sourceRef":self.source["sourceRef"]}),
        )
    }
    fn accept(&self, view: &Value) -> Result<Value, OrchestrationError> {
        operation(
            &self.owner,
            json!({"type":"apply","sourceRef":self.source["sourceRef"],
            "review":view["review"],"confirmed":true}),
        )
    }
    fn untouched(&self) {
        assert_eq!(count(&self.owner), 0);
        let store = self.owner.store_guard().unwrap();
        assert_eq!(store.query_budget_status(SCOPE).unwrap().unknown_nano, "20");
        let rows: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM audit_log WHERE policy='billing.subscription.file.v1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(rows, 0);
    }
}

#[test]
fn r321_private_report_requires_confirmation_and_returns_the_exact_latest_revision() {
    let d = Delivery::new();
    assert_eq!(
        d.check().unwrap(),
        json!({"status":"waiting","source":d.source})
    );
    let raw = d.f.sign(trust::SUBSCRIPTION_DOMAIN, &d.bill);
    d.write(&format!("{raw}\r\n"));
    let view = d.check().unwrap();
    assert_eq!(view["status"], "review");
    assert_eq!(view["source"], d.source);
    assert_eq!(view["summary"]["balance"]["remainingNano"], "94");
    assert_eq!(view["summary"]["replay"], false);
    d.untouched();
    let saved = d.accept(&view).unwrap();
    assert_eq!(saved["status"], "applied");
    assert_eq!(saved["source"], d.source);
    assert_eq!(saved["review"], view["review"]);
    assert_eq!(saved["summary"], view["summary"]);
    assert_eq!(saved["recorded"], view["summary"]["balance"]);
    assert_eq!(saved["recorded"], history(&d.owner)["items"][0]);
    assert_eq!(
        std::fs::read_to_string(&d.file).unwrap(),
        format!("{raw}\r\n")
    );
    assert!(d.accept(&view).is_err());
    assert!(d.check().is_err());
    let audit: String = d
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT result FROM audit_log WHERE policy='billing.subscription.file.v1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    for token in [
        "verified-a",
        "test-issuer",
        "proof-7",
        "report-1",
        "signatureHex",
        "billing-inbox",
        ".json",
        "dispatchId",
    ] {
        assert!(
            !view.to_string().contains(token)
                && !saved.to_string().contains(token)
                && !audit.contains(token)
        );
    }
    let mut next = d.bill.clone();
    next["revision"] = json!(2);
    next["usedNano"] = json!("10");
    next["remainingNano"] = json!("90");
    d.install(&next);
    let corrected = d.check().unwrap();
    assert_eq!(corrected["summary"]["previous"], saved["recorded"]);
    let receipt = d.accept(&corrected).unwrap();
    assert_eq!(receipt["recorded"]["revision"], "2");
    assert_eq!(receipt["recorded"]["remainingNano"], "90");
    assert_eq!(count(&d.owner), 2);
    assert_eq!(
        d.owner
            .store_guard()
            .unwrap()
            .query_budget_status(SCOPE)
            .unwrap()
            .unknown_nano,
        "20"
    );
    d.install(&d.bill);
    assert!(d.check().is_err());
    assert_eq!(history(&d.owner)["items"][0], receipt["recorded"]);
}

#[test]
fn r321_report_ticket_is_one_use_and_never_authorizes_a_different_channel_or_source() {
    let d = Delivery::new();
    d.install(&d.bill);
    let file = d.check().unwrap();
    assert!(apply(&d.owner, &d.f, &d.bill, &file).is_err());
    assert!(d.accept(&file).is_err());
    let manual = review(&d.owner, &d.f, &d.bill).unwrap();
    assert!(d.accept(&manual).is_err());
    assert!(apply(&d.owner, &d.f, &d.bill, &manual).is_err());
    let prior = d.check().unwrap();
    let newest = d.check().unwrap();
    assert!(d.accept(&prior).is_err());
    let dropped = call(
        &d.owner,
        json!({"type":"dismiss","review":newest["review"]}),
    )
    .unwrap();
    assert_eq!(dropped["status"], "dismissed");
    assert!(d.accept(&newest).is_err());
    for (field, value) in [
        ("confirmed", json!(false)),
        ("sourceRef", json!("0".repeat(64))),
    ] {
        let view = d.check().unwrap();
        let mut wrong = json!({"type":"apply","confirmed":true,"review":view["review"],"sourceRef":d.source["sourceRef"]});
        wrong[field] = value;
        assert!(operation(&d.owner, wrong).is_err());
        assert!(d.accept(&view).is_err());
    }
    d.untouched();
}

#[test]
fn r321_issuer_profile_session_report_terms_expiry_and_wrong_file_type_are_rejected() {
    let d = Delivery::new();
    for (field, value) in [
        ("reportId", json!("raw id")),
        ("profileGeneration", json!("generation-b")),
        ("dispatchId", json!("unknown")),
        ("cycleEndMs", json!(200)),
        ("revision", json!(0)),
        ("issuedAtMs", json!(now_ms() + 700000)),
        ("remainingNano", json!("95")),
    ] {
        let mut changed = d.bill.clone();
        changed[field] = value;
        d.install(&changed);
        assert!(d.check().is_err(), "{field}");
    }
    for (field, value) in [
        ("account", json!("other")),
        ("issuer", json!("untrusted")),
        ("instance", json!("removed")),
        ("generation", json!(2)),
        ("proofId", json!("rotated")),
    ] {
        let mut bad = d.bill.clone();
        bad["identity"][field] = value;
        d.install(&bad);
        assert!(d.check().is_err(), "{field}");
    }
    let raw = d.f.sign(trust::SUBSCRIPTION_DOMAIN, &d.bill);
    for payload in [
        d.f.sign(trust::PAGE_DOMAIN, &d.bill),
        d.f.sign(trust::INVOICE_DOMAIN, &d.bill),
        format!("{raw}\n{raw}\n"),
        "x".repeat(trust::MAX_ENVELOPE + 1),
    ] {
        d.write(&payload);
        assert!(d.check().is_err());
    }
    let page = d.file.with_extension("jsonl");
    std::fs::rename(&d.file, &page).unwrap();
    assert_eq!(d.check().unwrap()["status"], "waiting");
    d.untouched();
}

#[test]
fn r321_replacement_missing_file_or_a_new_ledger_entry_invalidates_a_prior_review() {
    let d = Delivery::new();
    d.install(&d.bill);
    let preview = d.check().unwrap();
    let mut replacement = d.bill.clone();
    replacement["revision"] = json!(2);
    d.install(&replacement);
    assert!(d.accept(&preview).is_err());
    let replacement_view = d.check().unwrap();
    std::fs::remove_file(&d.file).unwrap();
    assert!(d.accept(&replacement_view).is_err());
    d.untouched();
    d.install(&d.bill);
    let fresh = d.check().unwrap();
    let mut another = d.bill.clone();
    another["planId"] = json!("another");
    another["reportId"] = json!("distinct-report");
    let manual = review(&d.owner, &d.f, &another).unwrap();
    assert!(d.accept(&fresh).is_err());
    apply(&d.owner, &d.f, &another, &manual).unwrap();
    let review = d.check().unwrap();
    let dispatch = d.bill["dispatchId"].as_str().unwrap();
    invoice(&d.owner, &d.f, dispatch, 1, 7);
    assert!(d.accept(&review).is_err());
    assert_eq!(count(&d.owner), 1);
}

#[test]
fn r321_reused_report_ids_and_silent_revision_rebinding_do_not_create_another_cycle() {
    let d = Delivery::new();
    d.install(&d.bill);
    d.accept(&d.check().unwrap()).unwrap();
    for (field, value) in [
        ("reportId", json!("new-id")),
        ("cycleEndMs", json!(now_ms() + 800000)),
        ("planId", json!("annual")),
        ("currency", json!("GBP")),
    ] {
        let mut changed = d.bill.clone();
        changed["revision"] = json!(2);
        changed[field] = value;
        d.install(&changed);
        assert!(d.check().is_err(), "{field}");
    }
    assert_eq!(count(&d.owner), 1);
}

#[test]
fn r321_main_writer_revocation_generation_and_audit_failures_never_record_a_file() {
    let d = Delivery::new();
    d.install(&d.bill);
    let op =
        json!({"type":"inbox","operation":{"type":"review","sourceRef":d.source["sourceRef"]}});
    let epoch = d.owner.capture_request_epoch(COMMAND).unwrap();
    assert!(execute(&d.owner, "detached", epoch, request(op.clone())).is_err());
    let wrong = serde_json::from_value(json!({"generation":"other","action":op})).unwrap();
    assert!(execute(&d.owner, "main", epoch, wrong).is_err());
    for field in ["path", "filename", "issuer", "statement", "generation"] {
        let mut extra = op.clone();
        extra["operation"][field] = json!("foreign");
        assert!(
            serde_json::from_value::<Request>(json!({"generation":"generation-a","action":extra}))
                .is_err()
        );
    }
    let view = d.check().unwrap();
    d.owner.on_vault_locked(now_ms()).unwrap();
    assert!(d.check().is_err());
    d.owner.on_vault_unlocked();
    assert!(d.accept(&view).is_err());
    let current = d.check().unwrap();
    d.f.pin(true);
    assert_eq!(catalog(&d.owner), json!([]));
    assert!(d.accept(&current).is_err());
    d.f.pin(false);
    let fresh = d.check().unwrap();
    d.owner
        .store_guard()
        .unwrap()
        .conn
        .execute_batch(
            "CREATE TRIGGER fail_report_audit BEFORE INSERT ON audit_log
         WHEN NEW.policy='billing.subscription.file.v1'
         BEGIN SELECT RAISE(ABORT,'audit unavailable'); END;",
        )
        .unwrap();
    assert!(d.accept(&fresh).is_err());
    d.untouched();
}

#[test]
#[ignore = "Hosted QA only, checks the native private file, replacement, link protections and restart"]
fn native_agent_subscription_inbox_private_delivery_reopen_and_link_denial() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let mut d = Delivery::new();
    d.install(&d.bill);
    let first = d.check().unwrap();
    d.install(&d.bill);
    assert!(d.accept(&first).is_err());
    let next = d.check().unwrap();
    let other = d.owner.data_dir().unwrap().join("linked-report.json");
    std::fs::hard_link(&d.file, &other).unwrap();
    assert!(d.check().is_err());
    assert!(d.accept(&next).is_err());
    std::fs::remove_file(&other).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::{PermissionsExt, symlink};
        std::fs::set_permissions(&d.file, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(d.check().is_err());
        std::fs::set_permissions(&d.file, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::rename(&d.file, &other).unwrap();
        symlink(&other, &d.file).unwrap();
        assert!(d.check().is_err());
        std::fs::remove_file(&d.file).unwrap();
        std::fs::rename(&other, &d.file).unwrap();
    }
    let review = d.check().unwrap();
    let receipt = d.accept(&review).unwrap();
    let profile = d.owner.data_dir().unwrap().to_owned();
    drop(d.owner);
    d.owner = OrchestrationService::open_persistent(&profile, "generation-a").unwrap();
    assert_eq!(history(&d.owner)["items"][0], receipt["recorded"]);
    assert!(d.accept(&review).is_err());
    assert!(d.check().is_err());
    assert!(d.file.is_file());
}
