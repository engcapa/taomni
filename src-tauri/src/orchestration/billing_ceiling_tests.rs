use super::*;
use crate::orchestration::billing_ceiling::Ceiling;

fn grant_charge_authority() {
    trust::TEST_ISSUERS.with(|v| {
        let mut pins: Value = serde_json::from_str(v.borrow().as_ref().unwrap()).unwrap();
        pins[0]["canGuaranteeRequestCharge"] = json!(true);
        v.replace(Some(pins.to_string()));
    });
}

#[test]
fn r101_an_ordinary_credential_pin_never_guarantees_spend() {
    let f = Fixture::new();
    let id: Identity = serde_json::from_value(f.identity()).unwrap();
    assert!(Ceiling::from_proof(&id, "10", 2).is_err());
    grant_charge_authority();
    for (amount, n) in [
        ("0", 1),
        ("01", 2),
        ("1.50", 2),
        ("-3", 1),
        ("10", 17),
        ("1", 0),
        ("1000000000000000000", 1),
        ("999999999999999999", 2),
        ("340282366920938463463374607431768211455", 2),
    ] {
        assert!(
            Ceiling::from_proof(&id, amount, n).is_err(),
            "{amount} with {n}"
        );
    }
    let cap = Ceiling::from_proof(&id, "10", 2).unwrap();
    assert!(cap.fits(&json!({"estimatedTurnNano":"20"})));
    assert!(!cap.fits(&json!({"estimatedTurnNano":"19"})));
    assert!(!cap.fits(&json!({"estimatedTurnNano":20})));
    f.pin(true);
    grant_charge_authority();
    assert!(Ceiling::from_proof(&id, "10", 2).is_err());
}

#[test]
fn r101_excess_invoice_is_booked_and_quarantines_the_issuer_after_correction() {
    let f = Fixture::new();
    grant_charge_authority();
    let id: Identity = serde_json::from_value(f.identity()).unwrap();
    let cap = Ceiling::from_proof(&id, "10", 2).unwrap();
    let actor = AuthenticatedPrincipal::desktop_human("main", 110);
    let mut s = OrchestrationStore::open_in_memory("generation-a").unwrap();
    let (dispatch, epoch) = seeded(&mut s, &f, true);
    let witness = "c".repeat(64);
    s.bind_model_ceiling(&dispatch, epoch, &id, &cap, &witness)
        .unwrap();
    assert!(
        s.bind_model_ceiling(&dispatch, epoch, &id, &cap, &witness)
            .is_err()
    );
    #[cfg(target_os = "linux")]
    {
        assert!(
            s.verify_model_ceiling(&dispatch, epoch + 1, &id, &cap, &witness)
                .is_err()
        );
        assert!(
            s.verify_model_ceiling(&dispatch, epoch, &id, &cap, &"a".repeat(64))
                .is_err()
        );
        s.verify_model_ceiling(&dispatch, epoch, &id, &cap, &witness)
            .unwrap();
    }
    s.fence_stopped_actor(&dispatch, Some(epoch), &exit(true), 106)
        .unwrap();
    let mut bill = f.invoice(&dispatch);
    let submit = |s: &mut OrchestrationStore, b: &Value| {
        s.import_statement(
            &actor,
            &json!({"statement":f.sign(trust::INVOICE_DOMAIN,b)}),
            false,
            110,
        )
    };
    let first = submit(&mut s, &bill).unwrap().1;
    assert_eq!(
        first["ceiling"],
        json!({"totalNanoUsd":"20","breached":false})
    );
    s.verify_charge_issuer(&id).unwrap();
    bill["revision"] = json!(2);
    bill["grossNano"] = json!("48");
    bill["totalNano"] = json!("40");
    s.conn
        .execute_batch(
            "CREATE TRIGGER fail_quarantine BEFORE INSERT ON model_charge_breaches
         BEGIN SELECT RAISE(ABORT,'disk full'); END;",
        )
        .unwrap();
    assert!(submit(&mut s, &bill).is_err());
    s.verify_charge_issuer(&id).unwrap();
    assert_eq!(s.query_budget_status(SCOPE).unwrap().settled_nano, "17");
    s.conn
        .execute_batch("DROP TRIGGER fail_quarantine;")
        .unwrap();
    let breach = submit(&mut s, &bill).unwrap().1;
    assert_eq!(
        breach["ceiling"],
        json!({"totalNanoUsd":"20","breached":true})
    );
    assert_eq!(s.query_budget_status(SCOPE).unwrap().settled_nano, "40");
    assert!(s.verify_charge_issuer(&id).is_err());
    assert_eq!(submit(&mut s, &bill).unwrap().1, breach);
    let mut replacement = id.clone();
    replacement.instance = "new-instance".into();
    replacement.proof_id = "rotated".into();
    assert!(s.verify_charge_issuer(&replacement).is_err());
    replacement.key_id = "different-anchor".into();
    s.verify_charge_issuer(&replacement).unwrap();
    bill["revision"] = json!(3);
    bill["grossNano"] = json!("21");
    bill["totalNano"] = json!("13");
    let corrected = submit(&mut s, &bill).unwrap().1;
    assert_eq!(corrected["ceiling"]["breached"], true);
    assert_eq!(s.query_budget_status(SCOPE).unwrap().settled_nano, "13");
    assert!(s.verify_charge_issuer(&id).is_err());
    for sql in [
        "DELETE FROM model_turn_ceilings",
        "DELETE FROM model_charge_breaches",
        "UPDATE model_turn_ceilings SET total_nano_usd='1000'",
        "UPDATE model_charge_breaches SET actual_nano_usd='0'",
    ] {
        assert!(s.conn.execute(sql, []).is_err());
    }
    let breaches: i64 = s
        .conn
        .query_row("SELECT COUNT(*) FROM model_charge_breaches", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(breaches, 1);
}
