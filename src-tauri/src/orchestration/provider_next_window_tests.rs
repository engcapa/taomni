//! A proof for the next window is visible only as a schedule. Exercise the
//! real private seed, signed document, catalog, admitted writer and scheduler.
use super::*;

const SLOT: &str = "next-login";

fn next(root: &Path, f: &Fixture, slot: &str, identity: Value, from: i64, until: i64, seed: &[u8]) {
    provision(root, f, Some(slot), identity.clone(), seed);
    let cert = json!({"identity":identity,"credentialSha256":hex::encode(Sha256::digest(seed)),
        "validFromMs":from,"validUntilMs":until});
    let proof = root
        .join("provider-login/claude-code/accounts")
        .join(slot)
        .join("credential.proof.json");
    write_private_file(&proof, f.sign(trust::IDENTITY_DOMAIN, &cert).as_bytes()).unwrap();
}

fn decision(status: &Value) -> Value {
    let w = &status["nextWindows"][0];
    json!({"generation":"g","provider":PROVIDER,
    "rotate":{"review":status["review"],"confirmed":true,"action":{
        "kind":"scheduleNext","slotRef":w["slotRef"],
        "startsAtMs":w["startsAtMs"],"expiresAtMs":w["expiresAtMs"]
    }}})
}

fn perform(svc: &OrchestrationService, op: Value) -> Result<Value, OrchestrationError> {
    accounts::execute(
        svc,
        "main",
        svc.vault_epoch(),
        serde_json::from_value(op).unwrap(),
    )
}

fn setup() -> (tempfile::TempDir, Fixture, OrchestrationService, i64) {
    let dir = tempfile::tempdir().unwrap();
    let expiry = now_ms() + 360_000;
    let f = Fixture::new();
    stage(dir.path(), &f, expiry);
    next(
        dir.path(),
        &f,
        SLOT,
        successor(&f),
        expiry,
        expiry + 500_000,
        b"second",
    );
    let svc = OrchestrationService::open_persistent(dir.path(), "g").unwrap();
    (dir, f, svc, expiry)
}

#[test]
fn r821_future_proof_is_only_a_schedule_until_the_original_boundary_and_revalidates_on_use() {
    let (dir, _f, svc, expiry) = setup();
    let status = catalog(&svc);
    assert_eq!(status["items"].as_array().unwrap().len(), 1);
    assert_eq!(status["items"][0]["active"], true);
    assert_eq!(status["unavailable"], 0);
    let w = &status["nextWindows"][0];
    assert_eq!(w["startsAtMs"], expiry);
    assert_eq!(w["expiresAtMs"], expiry + 500_000);
    assert_eq!(w["credentialGeneration"], "4");
    let booked = perform(&svc, decision(&status)).unwrap();
    assert_eq!(booked["rotation"]["available"], false);
    assert_eq!(booked["rotation"]["nextWindow"], *w);
    assert_eq!(booked["items"], status["items"]);
    assert!(booked.get("nextWindows").is_none());
    assert_eq!(
        booked["rotationReceipt"],
        json!({"kind":"scheduleNext","atMs":expiry,
      "slotRef":w["slotRef"],"review":status["review"],"expiresAtMs":expiry+500_000})
    );
    for secret in [SLOT, "only-next", "verified-a", "credential.json", "second"] {
        assert!(!status.to_string().contains(secret));
        assert!(!booked.to_string().contains(secret));
    }
    assert!(perform(&svc, decision(&status)).is_err());
    svc.commit(|s| {
        gate::claim(s, true, expiry - 1)?;
        let login = accounts::login_for(s, dir.path(), PROVIDER, None, expiry - 1)?.unwrap();
        assert_eq!(login.identity.proof_id, "proof-7");
        assert!(
            crate::orchestration::provider_home::login_identity(
                dir.path(),
                PROVIDER,
                Some(SLOT),
                expiry - 1,
            )
            .is_err()
        );
        gate::claim(s, true, expiry)?;
        let login = accounts::login_for(s, dir.path(), PROVIDER, None, expiry)?.unwrap();
        assert_eq!(login.identity.proof_id, "only-next");
        gate::claim(s, true, expiry + 1)?;
        assert_eq!(
            s.conn
                .query_row(
                    "SELECT count(*) FROM events WHERE event_type='provider.rotation_applied'",
                    [],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
            1
        );
        assert!(accounts::login_for(s, dir.path(), PROVIDER, None, expiry + 500_000).is_err());
        Ok(())
    })
    .unwrap();
}

#[test]
fn r821_no_early_selection_ordinary_schedule_or_mutated_window_can_use_an_upcoming_proof() {
    let (_dir, _f, svc, expiry) = setup();
    let status = catalog(&svc);
    let id = &status["nextWindows"][0]["slotRef"];
    let epoch = svc.vault_epoch();
    let swap = json!({"generation":"g","provider":PROVIDER,
        "activate":{"review":status["review"],"confirmed":true,"slotRef":id}});
    assert!(perform(&svc, swap).is_err());
    let op = decision(&status);
    assert!(
        accounts::execute(
            &svc,
            "detached",
            epoch,
            serde_json::from_value(op.clone()).unwrap()
        )
        .is_err()
    );
    for action in [
        json!({"kind":"schedule","slotRef":id}),
        json!({"kind":"scheduleNext","slotRef":status["items"][0]["slotRef"],"startsAtMs":expiry,"expiresAtMs":expiry+500_000}),
        json!({"kind":"scheduleNext","slotRef":id,"startsAtMs":expiry-1,"expiresAtMs":expiry+500_000}),
        json!({"kind":"scheduleNext","slotRef":id,"startsAtMs":expiry,"expiresAtMs":expiry+499_999}),
    ] {
        let mut bad = op.clone();
        bad["rotate"]["action"] = action;
        assert!(perform(&svc, bad).is_err());
        assert_eq!(catalog(&svc), status);
    }
    svc.on_vault_locked(now_ms()).unwrap();
    assert!(perform(&svc, op.clone()).is_err());
    svc.on_vault_unlocked();
    assert!(perform(&svc, op).is_err());
    assert!(perform(&svc, decision(&catalog(&svc))).is_ok());
}

#[test]
fn r821_signed_windows_must_be_adjacent_distinct_and_match_the_active_login() {
    let (dir, f, svc, expiry) = setup();
    let valid = catalog(&svc);
    for fault in [
        "overlap",
        "gap",
        "different",
        "duration",
        "same-revision",
        "same-proof",
        "invalid-data",
    ] {
        let mut other = successor(&f);
        let mut from = expiry;
        let mut end = expiry + 500_000;
        match fault {
            "overlap" => from -= 1,
            "gap" => from += 1,
            "different" => other["account"] = json!("someone-else"),
            "duration" => end = from,
            "same-revision" => other["generation"] = f.identity()["generation"].clone(),
            "same-proof" => other["proofId"] = f.identity()["proofId"].clone(),
            _ => {}
        }
        next(dir.path(), &f, SLOT, other, from, end, b"second");
        if fault == "invalid-data" {
            let path = dir
                .path()
                .join("provider-login/claude-code/accounts/next-login/credential.json");
            write_private_file(&path, b"unapproved").unwrap();
        }
        let view = catalog(&svc);
        assert_eq!(view["unavailable"], 1, "{fault}");
        assert!(view.get("nextWindows").is_none(), "{fault}");
        assert!(perform(&svc, decision(&valid)).is_err(), "{fault}");
        assert!(catalog(&svc)["rotation"].is_null());
    }
    next(
        dir.path(),
        &f,
        SLOT,
        successor(&f),
        expiry,
        expiry + 500_000,
        b"second",
    );
    next(
        dir.path(),
        &f,
        "alternative",
        successor(&f),
        expiry,
        expiry + 500_000,
        b"second",
    );
    let view = catalog(&svc);
    assert!(view.get("nextWindows").is_none());
    assert_eq!(view["unavailable"], 2);
    assert!(perform(&svc, decision(&valid)).is_err());
}

#[test]
fn r821_changed_next_proof_or_issuer_blocks_the_original_rotation_without_fallback() {
    for fault in ["revision", "replaced", "revoked", "clock"] {
        let (dir, f, svc, expiry) = setup();
        perform(&svc, decision(&catalog(&svc))).unwrap();
        let mut at = expiry;
        match fault {
            "revision" => next(
                dir.path(),
                &f,
                SLOT,
                successor(&f),
                expiry,
                expiry + 600_000,
                b"second",
            ),
            "replaced" => next(
                dir.path(),
                &f,
                SLOT,
                successor(&f),
                expiry,
                expiry + 500_000,
                b"changed",
            ),
            "revoked" => f.pin(true),
            _ => at = expiry + 500_000,
        }
        if fault != "clock" {
            let plan = &catalog(&svc)["rotation"];
            assert_eq!(plan["available"], false);
            assert!(plan.get("nextWindow").is_none());
        }
        svc.commit(|s| {
            gate::claim(s, true, at)?;
            gate::claim(s, true, at + 1)?;
            assert_eq!(
                s.conn
                    .query_row(
                        "SELECT count(*) FROM events WHERE event_type='provider.rotation_blocked'",
                        [],
                        |r| r.get::<_, i64>(0)
                    )
                    .unwrap(),
                1
            );
            assert!(accounts::login_for(s, dir.path(), PROVIDER, None, at).is_err());
            Ok(())
        })
        .unwrap();
        assert_eq!(catalog(&svc)["requiresSelection"], true);
    }
}

#[test]
fn r821_scheduling_and_cancellation_preserve_witness_pins_and_strip_authority_from_backup() {
    let (dir, f, svc, expiry) = setup();
    let original = catalog(&svc);
    let booked = perform(&svc, decision(&original)).unwrap();
    let file = dir.path().join("copy.db");
    svc.store_guard().unwrap().backup_to_path(&file).unwrap();
    let snapshot = OrchestrationStore::open(&file, "g").unwrap();
    let raw: String = snapshot
        .conn
        .query_row(
            "SELECT value_json FROM settings WHERE key='provider.choice.v1.claude-code'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let object: Value = serde_json::from_str(&raw).unwrap();
    assert!(object.get("rotation").is_none());
    assert_eq!(object["suspended"], true);
    drop(snapshot);
    let cancelled =
        accounts::execute(&svc, "main", svc.vault_epoch(), rotation(&booked, true)).unwrap();
    assert!(cancelled["rotation"].is_null());
    assert_eq!(cancelled["nextWindows"], original["nextWindows"]);
    assert_eq!(cancelled["rotationReceipt"]["kind"], "cancel");
    assert_eq!(cancelled["rotationReceipt"]["atMs"], expiry);
    next(
        dir.path(),
        &f,
        SLOT,
        successor(&f),
        expiry,
        expiry + 500_000,
        b"changed",
    );
    assert!(catalog(&svc).get("nextWindows").is_none());
    assert!(perform(&svc, decision(&cancelled)).is_err());
    svc.commit(|s| {
        gate::claim(s, true, expiry)?;
        Ok(())
    })
    .unwrap();
    assert_eq!(inspect(&svc, expiry), "proof-7");
}

#[test]
fn r821_failed_event_rolls_back_the_plan_its_target_pin_and_the_selection() {
    let (dir, f, svc, expiry) = setup();
    let first = catalog(&svc);
    svc.store_guard()
        .unwrap()
        .conn
        .execute_batch(
            "CREATE TRIGGER refuse_next BEFORE INSERT ON events
         WHEN NEW.event_type='provider.rotation_scheduled'
         BEGIN SELECT RAISE(ABORT,'fail approval'); END;",
        )
        .unwrap();
    assert!(perform(&svc, decision(&first)).is_err());
    assert_eq!(catalog(&svc), first);
    svc.store_guard()
        .unwrap()
        .conn
        .execute("DROP TRIGGER refuse_next", [])
        .unwrap();
    next(
        dir.path(),
        &f,
        SLOT,
        successor(&f),
        expiry,
        expiry + 600_000,
        b"replacement",
    );
    let changed = catalog(&svc);
    assert_ne!(changed["review"], first["review"]);
    assert!(perform(&svc, decision(&first)).is_err());
    assert!(perform(&svc, decision(&changed)).is_ok());
}

#[path = "provider_window_history_tests.rs"]
mod history;

#[path = "provider_series_tests.rs"]
mod sequence;
