use super::*;
use sha2::Digest;

fn ask(f: &Fixture, id: &str) -> Value {
    let snapshot = f.service.subscribe("main").unwrap();
    assert!(
        snapshot
            .capabilities
            .iter()
            .any(|cap| cap == "sqlite.ownerReceipt")
    );
    let current = snapshot
        .approvals
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .unwrap();
    json!({
        "generation":"sqlite-object","subscriptionId":snapshot.subscription_id,
        "runId":current["runId"],"taskId":current["taskId"],"dispatchId":f.dispatch,
        "approvalId":id,"revision":current["revision"],"ownerRevision":current["ownerRevision"],
        "previewHash":current["previewHash"],"targetId":current["targetId"],
        "branch":current["preview"]["branch"],"createdAtMs":current["createdAtMs"],
        "expiresAtMs":current["expiresAtMs"],"sqliteApproval":{"type":"status"},
    })
}

fn withdraw(query: &Value, pending: &Value) -> Value {
    let mut cmd = query.clone();
    cmd["sqliteApproval"] = json!({"type":"withdraw","review":pending["review"],"confirmed":true});
    cmd
}

fn approved(f: &Fixture, name: &str) -> (String, Value) {
    let (ticket, decision) = f.prepare(name);
    f.approve(&format!("{name}-allow"), &decision);
    let query = ask(f, &ticket);
    (ticket, query)
}

async fn call(f: &Fixture, command: &Value) -> Result<Value, OrchestrationError> {
    owner::execute(
        f.service.clone(),
        "main",
        serde_json::from_value(command.clone()).unwrap(),
    )
    .await
}

fn status(view: &Value, state: &str) {
    assert_eq!(view["state"], state);
    assert_eq!(view.as_object().unwrap().len(), 14);
    assert_eq!(view["review"].is_string(), state == "pending");
    let raw = view.to_string();
    for secret in [
        "data.db",
        "items",
        "branch",
        "private_row",
        "private_default",
        "name",
        "columns",
        "lease-",
    ] {
        assert!(!raw.contains(secret));
    }
}

fn change(f: &Fixture, sql: &str) {
    f.service
        .with_store(|s| {
            s.conn.execute_batch(sql).unwrap();
            Ok(())
        })
        .unwrap();
}

fn replace(f: &Fixture) {
    f.service
        .leases
        .issue(
            &f.worker.subject,
            PrincipalRole::Worker,
            f.service.generation(),
            f.service.instance_id(),
            f.worker.run_id.clone(),
            Some(f.dispatch.clone()),
            f.worker.epoch.unwrap(),
            "cli",
            now_ms(),
        )
        .unwrap();
}

#[tokio::test]
async fn r976_one_approved_ticket_can_be_withdrawn_once_without_cancelling_the_next_one() {
    let f = Fixture::with_persistence(true);
    let (one, query) = approved(&f, "first");
    let (two, other) = approved(&f, "second");
    let ready = call(&f, &query).await.unwrap();
    status(&ready, "pending");
    assert!(call(&f, &withdraw(&other, &ready)).await.is_err());
    let stop = withdraw(&query, &ready);
    status(&call(&f, &stop).await.unwrap(), "withdrawn");
    assert!(call(&f, &stop).await.is_err());
    assert!(
        !f.read("no-longer-allowed", "data.db", "items", Some(&one))
            .ok
    );
    // An old v2 status request can recover the committed v3 outcome after
    // a lost cancellation response, but cannot authorize another action.
    let readback = call(&f, &query).await.unwrap();
    status(&readback, "withdrawn");
    assert_eq!(readback["revision"], "3");
    status(&call(&f, &ask(&f, &one)).await.unwrap(), "withdrawn");
    status(&call(&f, &other).await.unwrap(), "pending");
    assert!(f.read("other", "data.db", "items", Some(&two)).ok);
    status(&call(&f, &other).await.unwrap(), "consumed");
}

#[tokio::test]
async fn r976_consumption_proves_no_delivery_and_late_recall_cannot_replay_the_result() {
    let f = Fixture::with_persistence(true);
    let (id, query) = approved(&f, "read");
    let ready = call(&f, &query).await.unwrap();
    let output = f.read("consume", "data.db", "items", Some(&id));
    assert!(output.ok);
    assert_eq!(output.result.unwrap()["columnCount"], 2);
    let receipt = call(&f, &query).await.unwrap();
    status(&receipt, "consumed");
    assert!(receipt.get("delivered").is_none());
    assert!(call(&f, &withdraw(&query, &ready)).await.is_err());
    assert!(!f.read("replay", "data.db", "items", Some(&id)).ok);
    assert_eq!(call(&f, &query).await.unwrap(), receipt);
    let journal=f.service.with_store(|s|{
        Ok(s.conn.query_row(
            "SELECT group_concat(result) FROM audit_log WHERE operation_id=?1 AND policy='sqlite.table.receipt.v1'",
            [&id],|r|r.get::<_,String>(0)
        ).unwrap())
    }).unwrap();
    for secret in [
        "data.db",
        "private_default",
        "primaryKeyOrder",
        "worker:",
        "grantFingerprint",
        "lease-",
    ] {
        assert!(!journal.contains(secret));
    }
    assert!(!journal.contains(&f.lease.token));
    let raw = sha2::Sha256::digest(f.lease.token.as_bytes());
    assert!(!journal.contains(&hex::encode(raw)));
    f.service.leases.revoke_for_dispatch(&f.dispatch);
    assert_eq!(call(&f, &query).await.unwrap(), receipt);
}

#[tokio::test]
async fn r976_replaced_ambiguous_and_unverified_worker_leases_cannot_use_the_original_approval() {
    let f = Fixture::with_persistence(true);
    let (id, query) = approved(&f, "original");
    let pending = call(&f, &query).await.unwrap();
    let mut spoof = f.worker.clone();
    spoof.subject.push_str("-foreign");
    let params = json!({"action":ACTION,"engine":"sqlite","dbPath":"data.db","tableName":"items","approvalId":id});
    assert!(!f.call(&spoof, "spoof", "domain.execute", params).ok);
    replace(&f);
    status(&call(&f, &query).await.unwrap(), "inactive");
    assert!(!f.read("ambiguous", "data.db", "items", Some(&id)).ok);
    assert_eq!(f.service.leases.revoke_for_dispatch(&f.dispatch), 2);
    assert!(!f.read("missing", "data.db", "items", None).ok);
    replace(&f);
    assert!(!f.read("renewed", "data.db", "items", Some(&id)).ok);
    assert!(call(&f, &withdraw(&query, &pending)).await.is_err());
    status(&call(&f, &query).await.unwrap(), "inactive");
    let (new, query) = approved(&f, "new");
    assert!(f.read("new-consume", "data.db", "items", Some(&new)).ok);
    status(&call(&f, &query).await.unwrap(), "consumed");
}

#[tokio::test]
async fn r976_only_a_matching_main_primary_subscription_can_review_or_withdraw_this_target() {
    let f = Fixture::with_persistence(true);
    let (id, query) = approved(&f, "exact");
    let pending = call(&f, &query).await.unwrap();
    let stop = withdraw(&query, &pending);
    let other = f.service.subscribe("other").unwrap();
    assert!(
        !other
            .capabilities
            .iter()
            .any(|c| c == "sqlite.ownerReceipt")
    );
    for target in [&query, &stop] {
        assert!(
            owner::execute(
                f.service.clone(),
                "other",
                serde_json::from_value(target.clone()).unwrap()
            )
            .await
            .is_err()
        );
        for (key, value) in [
            ("subscriptionId", json!(other.subscription_id)),
            ("generation", json!("new")),
            ("taskId", json!("t")),
            ("dispatchId", json!("bad")),
            ("runId", json!("r")),
            ("targetId", json!("a / items")),
            ("previewHash", json!("5".repeat(64))),
            ("branch", json!("other")),
            ("approvalId", json!("missing")),
            ("ownerRevision", json!(2)),
            ("revision", json!("1")),
            ("expiresAtMs", json!(10)),
            ("createdAtMs", json!(9)),
        ] {
            let mut x = target.clone();
            x[key] = value;
            assert!(call(&f, &x).await.is_err(), "{key}");
        }
    }
    let mut other = stop.clone();
    other["subscriptionId"] = json!(f.service.subscribe("main").unwrap().subscription_id);
    assert!(call(&f, &other).await.is_err());
    let mut declined = stop.clone();
    declined["sqliteApproval"]["confirmed"] = json!(false);
    assert!(call(&f, &declined).await.is_err());
    assert!(
        f.service
            .unsubscribe(query["subscriptionId"].as_str().unwrap())
    );
    assert!(call(&f, &stop).await.is_err());
    status(&call(&f, &ask(&f, &id)).await.unwrap(), "pending");
}

#[tokio::test]
async fn r976_vault_lock_and_grant_withdrawal_retire_pending_authority_without_claiming_success() {
    let f = Fixture::with_persistence(true);
    let (id, query) = approved(&f, "vault");
    let stop = withdraw(&query, &call(&f, &query).await.unwrap());
    f.service.on_vault_locked(now_ms()).unwrap();
    assert!(call(&f, &query).await.is_err());
    assert!(call(&f, &stop).await.is_err());
    f.service.on_vault_unlocked();
    status(&call(&f, &ask(&f, &id)).await.unwrap(), "expired");
    assert!(!f.read("locked", "data.db", "items", Some(&id)).ok);

    let f = Fixture::with_persistence(true);
    let (id, query) = approved(&f, "grant");
    let stop = withdraw(&query, &call(&f, &query).await.unwrap());
    change(&f, "UPDATE grants SET revoked_at=1");
    status(&call(&f, &query).await.unwrap(), "inactive");
    assert!(call(&f, &stop).await.is_err());
    assert!(
        !f.read("after-grant-revoke", "data.db", "items", Some(&id))
            .ok
    );
}

#[tokio::test]
async fn r976_partial_or_forged_approval_records_do_not_prove_or_authorize_a_projection() {
    for sql in [
        "DELETE FROM audit_log WHERE policy='sqlite.table.receipt.v1'",
        "UPDATE audit_log SET result='{}' WHERE policy='sqlite.table.receipt.v1'",
        "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
           SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log WHERE policy='sqlite.table.receipt.v1'",
        "UPDATE approvals SET preview_json=json_set(preview_json,'$.summary','different')",
        "UPDATE approvals SET owner_revision=2",
        "UPDATE approvals SET action_binding_json=json_set(action_binding_json,'$.argsHash','changed')",
        "UPDATE approvals SET consumed_at=created_at",
        "UPDATE events SET projection_json='{}' WHERE event_type='approval.opened'",
        "UPDATE events SET projection_json='{}' WHERE event_type='approval.decided'",
        "UPDATE approvals SET preview_json=json_remove(preview_json,'$.receiptVersion')",
    ]{
        let f=Fixture::with_persistence(true);
        let (id,query)=approved(&f,"tamper");
        let stop=withdraw(&query,&call(&f,&query).await.unwrap());
        change(&f,sql);
        assert!(call(&f,&query).await.is_err(),"{sql}");
        assert!(call(&f,&stop).await.is_err(),"{sql}");
        assert!(!f.read("attempt","data.db","items",Some(&id)).ok,"{sql}");
    }
}

#[tokio::test]
async fn r976_failed_consume_and_withdraw_journals_roll_back_in_the_original_transaction() {
    let f = Fixture::with_persistence(true);
    let (id, query) = approved(&f, "trigger");
    let stop = withdraw(&query, &call(&f, &query).await.unwrap());
    change(
        &f,
        "CREATE TEMP TRIGGER fail_receipt BEFORE INSERT ON audit_log
        WHEN NEW.policy='sqlite.table.receipt.v1' BEGIN SELECT RAISE(ABORT,'test'); END",
    );
    assert!(!f.read("read-abort", "data.db", "items", Some(&id)).ok);
    assert!(call(&f, &stop).await.is_err());
    status(&call(&f, &query).await.unwrap(), "pending");
    change(
        &f,
        "DROP TRIGGER fail_receipt;
        CREATE TEMP TRIGGER drift AFTER INSERT ON audit_log WHEN NEW.decision='withdrawn'
        BEGIN UPDATE grants SET revoked_at=1; END",
    );
    assert!(call(&f, &stop).await.is_err());
    status(&call(&f, &query).await.unwrap(), "pending");
    change(
        &f,
        "DROP TRIGGER drift;
        CREATE TEMP TRIGGER drift_owner AFTER INSERT ON audit_log WHEN NEW.decision='withdrawn'
        BEGIN UPDATE runs SET coordinator_principal='someone-else'; END",
    );
    assert!(call(&f, &stop).await.is_err());
    status(&call(&f, &query).await.unwrap(), "pending");
    change(&f, "DROP TRIGGER drift_owner");
    status(&call(&f, &stop).await.unwrap(), "withdrawn");
}

#[tokio::test]
async fn r976_arbitrates_ownership_with_in_flight_consumption_without_partial_success() {
    let f = Arc::new(Fixture::with_persistence(true));
    let (id, query) = approved(&f, "race");
    let stop = withdraw(&query, &call(&f, &query).await.unwrap());
    let reader = f.clone();
    let work = tokio::task::spawn_blocking(move || {
        reader
            .read("race-consume", "data.db", "items", Some(&id))
            .ok
    });
    let withdrawn = call(&f, &stop).await.is_ok();
    let consumed = work.await.unwrap();
    assert_ne!(withdrawn, consumed);
    status(
        &call(&f, &query).await.unwrap(),
        if consumed { "consumed" } else { "withdrawn" },
    );
}

#[test]
fn r976_owner_envelope_rejects_worker_commands_hidden_data_and_unbound_selector_fields() {
    let f = Fixture::with_persistence(true);
    let (_, query) = approved(&f, "envelope");
    assert!(
        serde_json::from_value::<crate::orchestration::worker_sessions::Request>(query.clone())
            .is_err()
    );
    for field in [
        "command",
        "sql",
        "role",
        "lease",
        "columns",
        "includeResults",
    ] {
        let mut x = query.clone();
        x[field] = json!(true);
        assert!(serde_json::from_value::<owner::Request>(x).is_err());
        let mut x = query.clone();
        x["sqliteApproval"][field] = json!(true);
        assert!(serde_json::from_value::<owner::Request>(x).is_err());
    }
}

#[cfg(target_os = "linux")]
#[path = "owner_hosted.rs"]
mod hosted;

// Release the old writer entirely. A fresh subscription has no old
// in-memory leases or sessions to rely on.
fn restart(f: Fixture) -> Fixture {
    let Fixture {
        _dir,
        root,
        service,
        lease,
        human,
        worker,
        dispatch,
    } = f;
    drop(service);
    let service =
        Arc::new(OrchestrationService::open_persistent(_dir.path(), "sqlite-object").unwrap());
    let indexed: bool = service
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='index'
             AND name='approval_sqlite_history' AND tbl_name='events')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(indexed, "private receipt history must survive reopening");
    Fixture {
        _dir,
        root,
        service,
        lease,
        human,
        worker,
        dispatch,
    }
}

#[tokio::test]
async fn r976_reopen_preserves_only_proven_facts_and_expires_orphaned_consent() {
    let f = Fixture::with_persistence(true);
    let (first, query) = approved(&f, "pending");
    let (other, second) = approved(&f, "consumed");
    let (last, third) = approved(&f, "withdrawn");
    assert!(f.read("consume", "data.db", "items", Some(&other)).ok);
    let consumed = call(&f, &second).await.unwrap();
    let stop = withdraw(&third, &call(&f, &third).await.unwrap());
    let withdrawn = call(&f, &stop).await.unwrap();
    let f = restart(f);
    for stale in [query, second, third, stop] {
        assert!(call(&f, &stale).await.is_err());
    }
    for (id, prior) in [(other, consumed), (last, withdrawn)] {
        let current = call(&f, &ask(&f, &id)).await.unwrap();
        status(&current, prior["state"].as_str().unwrap());
        assert_eq!(current["recordedAtMs"], prior["recordedAtMs"]);
        assert!(!f.read("do-not-replay", "data.db", "items", Some(&id)).ok);
    }
    status(&call(&f, &ask(&f, &first)).await.unwrap(), "expired");
    assert!(!f.read("old-lease", "data.db", "items", Some(&first)).ok);
}

#[tokio::test]
async fn r976_backup_strips_private_approvals_and_proofs_without_changing_the_live_ticket() {
    let f = Fixture::with_persistence(true);
    let (live, query) = approved(&f, "live");
    let (used, _) = approved(&f, "used");
    assert!(f.read("consume", "data.db", "items", Some(&used)).ok);
    let (old, _) = f.prepare("legacy");
    change(&f, "DELETE FROM audit_log WHERE operation_id IN (SELECT id FROM approvals WHERE state='open');
        UPDATE approvals SET preview_json=json_remove(preview_json,'$.receiptVersion') WHERE state='open'");
    let ready = call(&f, &query).await.unwrap();
    let copy = f._dir.path().join("export.db");
    f.service.with_store(|s| s.backup_to_path(&copy)).unwrap();
    let conn = rusqlite::Connection::open(&copy).unwrap();
    for id in [&live, &used, &old] {
        let preview: String = conn.query_row(
            "SELECT preview_json FROM approvals WHERE id=?1 AND target_id='' AND preview_hash=''
              AND action_binding_json IS NULL AND canonical_args_json IS NULL AND reason IS NULL
              AND (state='expired' OR consumed_at IS NOT NULL)",[id], |r|r.get(0)
        ).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&preview).unwrap(),
            json!({"scope":"sqlite.table.metadata.once","redacted":true})
        );
    }
    let count: i64 = conn
        .query_row(
            "SELECT count(*) FROM audit_log WHERE policy='sqlite.table.receipt.v1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
    drop(conn);
    let bytes = fs::read(copy).unwrap();
    for secret in [
        "data.db",
        "primaryKeyOrder",
        "sqlite.table.receipt.v1",
        "private_row",
    ] {
        assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()));
    }
    assert_eq!(call(&f, &query).await.unwrap(), ready);
    status(
        &call(&f, &withdraw(&query, &ready)).await.unwrap(),
        "withdrawn",
    );
}

#[tokio::test]
async fn r976_withdrawal_is_private_and_requires_original_run_ownership() {
    let f = Fixture::with_persistence(true);
    let (ticket, query) = approved(&f, "hidden");
    let stop = withdraw(&query, &call(&f, &query).await.unwrap());
    let other =
        Arc::new(OrchestrationService::open_read_only(f._dir.path(), "sqlite-object").unwrap());
    let observer = other.subscribe("main").unwrap();
    assert!(
        !observer
            .capabilities
            .iter()
            .any(|c| c == "sqlite.ownerReceipt")
    );
    let mut input = stop.clone();
    input["subscriptionId"] = json!(observer.subscription_id);
    assert!(
        owner::execute(other, "main", serde_json::from_value(input).unwrap())
            .await
            .is_err()
    );
    change(&f, "UPDATE runs SET coordinator_principal='foreign'");
    assert!(call(&f, &query).await.is_err());
    assert!(call(&f, &stop).await.is_err());
    change(&f, "UPDATE runs SET coordinator_principal='desktop-human'");
    status(&call(&f, &stop).await.unwrap(), "withdrawn");
    let visible = |actor: &AuthenticatedPrincipal, id: &str| {
        let read = f.call(
            actor,
            id,
            "events.since",
            json!({"generation":"sqlite-object","afterSeq":"0"}),
        );
        assert!(read.ok);
        read.result.unwrap()["events"].as_array().unwrap().clone()
    };
    let main = visible(&f.human, "main-visible");
    let other = visible(
        &AuthenticatedPrincipal::desktop_human("detached", now_ms()),
        "detached-hidden",
    );
    assert_eq!(main.len(), other.len());
    let current = main
        .iter()
        .position(|ev| ev["entityId"] == ticket && ev["eventType"] == "approval.sqlite_withdrawn")
        .unwrap();
    assert_eq!(main[current]["seq"], other[current]["seq"]);
    assert_eq!(other[current]["eventType"], "projection.invalidated");
    assert!(other[current]["projection"].is_null());
    assert_eq!(other[current]["entityId"], "");
}

#[tokio::test]
async fn r976_surviving_consume_or_withdrawal_events_block_partial_rollback_replay() {
    for consume in [true, false] {
        let f = Fixture::with_persistence(true);
        let (id, query) = approved(&f, "event");
        let stop = withdraw(&query, &call(&f, &query).await.unwrap());
        if consume {
            assert!(f.read("read", "data.db", "items", Some(&id)).ok);
        } else {
            status(&call(&f, &stop).await.unwrap(), "withdrawn");
        }
        change(
            &f,
            "DELETE FROM audit_log WHERE policy='sqlite.table.receipt.v1' AND decision!='issued';
            UPDATE approvals SET consumed_at=NULL,version=2,decision='allow',state='allowed'",
        );
        assert!(call(&f, &query).await.is_err());
        assert!(call(&f, &stop).await.is_err());
        assert!(!f.read("replay", "data.db", "items", Some(&id)).ok);
    }
}
