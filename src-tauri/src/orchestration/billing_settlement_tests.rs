use super::*;

const GENERATION: &str = "generation-a";

fn open(f: &Fixture, confirmed: bool) -> (tempfile::TempDir, OrchestrationService, String) {
    let directory = tempfile::tempdir().unwrap();
    let service = OrchestrationService::open_persistent(directory.path(), GENERATION).unwrap();
    let id = service
        .with_store(|s| {
            let (id, epoch) = seeded(s, f, true);
            if confirmed {
                s.fence_stopped_actor(&id, Some(epoch), &exit(true), 106)
                    .unwrap();
            }
            Ok(id)
        })
        .unwrap();
    (directory, service, id)
}

fn read(service: &OrchestrationService) -> Result<Value, OrchestrationError> {
    history::read(
        service,
        "main",
        service.capture_request_epoch(history::COMMAND)?,
        GENERATION,
        None,
        Some(history::Review::Settlement),
    )
}

#[test]
fn r496_only_reviewed_payment_codes_have_an_exact_statement_conversion() {
    let f = Fixture::new();
    let mut bill = foreign(&f, "dispatch");
    let mut codes = Vec::new();
    for a in b'A'..=b'Z' {
        for b in b'A'..=b'Z' {
            for c in b'A'..=b'Z' {
                let code = String::from_utf8(vec![a, b, c]).unwrap();
                if !currency::supported(&code) {
                    continue;
                }
                codes.push(code.clone());
                bill["currency"] = json!(code);
                let statement: Statement = serde_json::from_value(bill.clone()).unwrap();
                if code == "USD" {
                    assert!(statement.usd_amounts().is_err());
                } else {
                    assert_eq!(statement.usd_amounts().unwrap(), (28, 11), "{code}");
                    let mut missing = bill.clone();
                    missing.as_object_mut().unwrap().remove("usdSettlement");
                    let missing: Statement = serde_json::from_value(missing).unwrap();
                    assert!(missing.usd_amounts().is_err(), "{code}");
                }
            }
        }
    }
    assert_eq!(codes.len(), 155);
    for value in [
        "AED", "BHD", "CNY", "EUR", "KWD", "VND", "USD", "XAF", "XCG", "XPF", "ZAR", "ZWG",
    ] {
        assert!(currency::supported(value));
    }
}

#[test]
fn r496_funds_metals_testing_and_unsupported_codes_cannot_settle_a_real_reservation() {
    let f = Fixture::new();
    let (_dir, service, id) = open(&f, true);
    let mut bill = foreign(&f, &id);
    for currency in [
        "BOV",
        "CHE",
        "CHW",
        "CLF",
        "COU",
        "MXV",
        "USN",
        "UYI",
        "UYW",
        "XAD",
        "XAG",
        "XAU",
        "XBA",
        "XBB",
        "XBC",
        "XBD",
        "XDR",
        "XPD",
        "XPT",
        "XSU",
        "XTS",
        "XUA",
        "XXX",
        "usd",
        "ZZZ",
        "XCG ",
        "ZZ",
        "USDT",
        "AED\n",
        "ＵＳＤ",
    ] {
        bill["currency"] = json!(currency);
        assert!(
            service.commit(|s| submit(s, &f, &bill)).is_err(),
            "{currency}"
        );
    }
    assert_eq!(read(&service).unwrap()["items"], json!([]));
    service
        .with_store(|s| {
            let status = s.query_budget_status(SCOPE).unwrap();
            assert_eq!(status.unknown_nano, "20");
            assert_eq!(status.settled_nano, "0");
            Ok(())
        })
        .unwrap();
}

#[test]
fn r496_exact_signed_conversion_exposes_only_public_arithmetic_and_the_original_dates() {
    let f = Fixture::new();
    let (_dir, service, id) = open(&f, true);
    let mut bill = foreign(&f, &id);
    bill["currency"] = json!("KWD");
    bill["usdSettlement"]["quote"]["quoteId"] = json!("issuer-private-identifier");
    service.commit(|s| submit(s, &f, &bill)).unwrap();
    let report = read(&service).unwrap();
    assert_eq!(report["review"], "settlementV1");
    assert_eq!(report["items"][0]["currency"], "KWD");
    assert_eq!(report["items"][0]["budgetNano"], "11");
    assert_eq!(report["items"][0]["held"], false);
    assert_eq!(
        report["items"][0]["settlement"],
        json!({
            "effectiveAtMs":102, "usdNumerator":"11","sourceDenominator":"10",
            "grossNanoUsd":"28","grossRoundedUp":true,"netRoundedUp":false
        })
    );
    for private in [
        "quoteId",
        "issuer-private-identifier",
        "signatureHex",
        "verified-a",
        "nativeSession",
        "dispatchId",
        "credential",
        "proof-7",
        &id,
    ] {
        assert!(!report.to_string().contains(private));
    }
    let legacy = history::read(
        &service,
        "main",
        service.capture_request_epoch(history::COMMAND).unwrap(),
        GENERATION,
        None,
        None,
    )
    .unwrap();
    assert!(legacy.get("review").is_none());
    assert!(legacy["items"][0].get("settlement").is_none());
    let mut same = report;
    same.as_object_mut().unwrap().remove("review");
    same["items"][0]
        .as_object_mut()
        .unwrap()
        .remove("settlement");
    assert_eq!(same, legacy);
}

#[test]
fn r496_held_revision_keeps_original_quote_and_rounding_after_reopen() {
    let f = Fixture::new();
    let (dir, service, id) = open(&f, false);
    let mut bill = foreign(&f, &id);
    bill["currency"] = json!("VND");
    service.commit(|s| submit(s, &f, &bill)).unwrap();
    bill["revision"] = json!(2);
    bill["subscription"]["coveredNano"] = json!("16");
    bill["totalNano"] = json!("1");
    bill["usdSettlement"]["totalNano"] = json!("2");
    let mut other = bill.clone();
    other["usdSettlement"]["quote"]["effectiveAtMs"] = json!(101);
    assert!(service.commit(|s| submit(s, &f, &other)).is_err());
    service.commit(|s| submit(s, &f, &bill)).unwrap();
    drop(service);
    let current = OrchestrationService::open_persistent(dir.path(), GENERATION).unwrap();
    let report = read(&current).unwrap();
    assert_eq!(report["items"].as_array().unwrap().len(), 1);
    let row = &report["items"][0];
    assert_eq!(row["held"], true);
    assert_eq!(row["revision"], "2");
    assert_eq!(row["settlement"]["netRoundedUp"], true);
    assert_eq!(row["settlement"]["effectiveAtMs"], 102);
    assert_eq!(row["budgetNano"], "2");
    current
        .with_store(|s| {
            assert_eq!(s.query_budget_status(SCOPE).unwrap().unknown_nano, "20");
            Ok(())
        })
        .unwrap();
}

#[test]
fn r496_usd_has_no_conversion_even_on_a_reviewed_page() {
    let f = Fixture::new();
    let (_dir, service, id) = open(&f, true);
    service.commit(|s| submit(s, &f, &f.invoice(&id))).unwrap();
    let report = read(&service).unwrap();
    let row = &report["items"][0];
    assert_eq!(row["currency"], "USD");
    assert_eq!(row.get("settlement"), Some(&Value::Null));
    assert_eq!(row["budgetNano"], row["totalNano"]);
    assert_eq!(report["review"], "settlementV1");
    for invalid in [
        json!(0),
        json!("true"),
        json!("settlementV2"),
        json!({"mode": "settlementV1"}),
        json!(false),
    ] {
        assert!(serde_json::from_value::<history::Review>(invalid).is_err());
    }
    assert!(serde_json::from_value::<history::Review>(json!("settlementV1")).is_ok());
}

#[test]
fn r496_zero_net_and_full_width_rates_do_not_invent_a_rounding_increment() {
    let f = Fixture::new();
    let (_dir, service, id) = open(&f, true);
    let mut bill = foreign(&f, &id);
    bill["currency"] = json!("XCG");
    bill["totalNano"] = json!("0");
    bill["subscription"]["coveredNano"] = json!("17");
    let max = u64::MAX.to_string();
    bill["usdSettlement"] = json!({"grossNano":"25","totalNano":"0","quote":{
        "quoteId":"fixed","effectiveAtMs":105,"usdNumerator":max,"sourceDenominator":max}});
    service.commit(|s| submit(s, &f, &bill)).unwrap();
    let report = read(&service).unwrap();
    let row = &report["items"][0];
    assert_eq!(row["budgetNano"], "0");
    assert_eq!(row["settlement"]["grossRoundedUp"], false);
    assert_eq!(row["settlement"]["netRoundedUp"], false);
    assert_eq!(row["settlement"]["sourceDenominator"], max);
}

#[test]
fn r496_relocking_revocation_and_foreign_windows_remove_settlement_details() {
    let f = Fixture::new();
    let (_dir, service, id) = open(&f, false);
    service
        .commit(|s| submit(s, &f, &foreign(&f, &id)))
        .unwrap();
    let epoch = service.capture_request_epoch(history::COMMAND).unwrap();
    let inspect = |window, generation| {
        history::read(
            &service,
            window,
            epoch,
            generation,
            None,
            Some(history::Review::Settlement),
        )
    };
    assert!(inspect("other", GENERATION).is_err());
    assert!(inspect("main", "another-generation").is_err());
    assert!(inspect("main", GENERATION).unwrap()["items"][0]["settlement"].is_object());
    f.pin(true);
    let revoked = read(&service).unwrap();
    assert_eq!(revoked["unavailable"], 1);
    assert_eq!(revoked["items"], json!([]));
    f.pin(false);
    service.on_vault_locked(now_ms()).unwrap();
    assert!(inspect("main", GENERATION).is_err());
    service.on_vault_unlocked();
    assert!(inspect("main", GENERATION).is_err());
}

#[test]
fn r496_conversion_pages_are_bound_to_the_same_statement_watermark() {
    let f = Fixture::new();
    let (_dir, service, id) = open(&f, false);
    let mut bill = foreign(&f, &id);
    service.commit(|s| submit(s, &f, &bill)).unwrap();
    service.commit(|s| {
        for i in 0..12 {
            s.conn.execute("INSERT INTO billing_turn_statements(dispatch_id,reservation_turn_id,revision,envelope,received_at_ms)
             VALUES(?1,?2,1,'private malformed record',109)",params![id,format!("unknown-{i}")]).unwrap();
        }
        Ok(())
    }).unwrap();
    let original = read(&service).unwrap();
    assert_eq!(original["unavailable"], 12);
    assert!(!original.to_string().contains("private"));
    let next = || {
        history::read(
            &service,
            "main",
            service.capture_request_epoch(history::COMMAND).unwrap(),
            GENERATION,
            Some(serde_json::from_value(original["next"].clone()).unwrap()),
            Some(history::Review::Settlement),
        )
    };
    assert_eq!(
        next().unwrap()["items"][0]["settlement"]["grossNanoUsd"],
        "28"
    );
    bill["revision"] = json!(2);
    service.commit(|s| submit(s, &f, &bill)).unwrap();
    assert!(next().is_err());
}

#[path = "billing_window_tests.rs"]
mod window_tests;
