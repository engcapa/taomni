use super::*;

fn window(service: &OrchestrationService, end: Option<Value>) -> Result<Value, OrchestrationError> {
    history::read(
        service,
        "main",
        service.capture_request_epoch(history::COMMAND)?,
        GENERATION,
        end.map(|c| serde_json::from_value(c).unwrap()),
        Some(serde_json::from_value(json!("settlementWindowV1")).unwrap()),
    )
}

fn add_charge(service: &OrchestrationService, f: &Fixture, i: usize) {
    add_with_limit(service, f, i, 100);
}

fn add_with_limit(service: &OrchestrationService, f: &Fixture, i: usize, limit: u128) {
    let session = format!("private-session-{i}");
    service
        .with_store(|s| {
            let (id, epoch) = seed_with_limit(s, f, true, &session, false, limit, |_, _| {});
            s.fence_stopped_actor(&id, Some(epoch), &exit(true), 106)
                .unwrap();
            let mut bill = f.invoice(&id);
            bill["nativeSession"] = json!(session);
            bill["receiptId"] = json!(format!("seen-{i}"));
            bill["grossNano"] = json!("9");
            bill["totalNano"] = json!("1");
            submit(s, f, &bill).unwrap();
            Ok(())
        })
        .unwrap();
}

#[test]
fn r1956_only_private_writer_snapshots_advertise_the_statement_window() {
    let f = Fixture::new();
    let (dir, owner, _) = open(&f, true);
    let observer = OrchestrationService::open_read_only(dir.path(), GENERATION).unwrap();
    for (svc, label, allowed, advertised) in [
        (&owner, "main", true, true),
        (&owner, "other", true, false),
        (&owner, "main", false, false),
        (&observer, "main", true, false),
    ] {
        let store = svc.store_guard().unwrap();
        let snapshot = store
            .build_snapshot_for_window("s".into(), label, allowed)
            .unwrap();
        assert_eq!(
            snapshot
                .capabilities
                .iter()
                .any(|v| v == "billing.settlementWindow"),
            advertised
        );
    }
    assert!(window(&observer, Some(json!({"watermark":"13","offset":12}))).is_err());
}

#[test]
fn r1957_window_rechecks_all_current_receipts_and_withholds_every_partial_result() {
    let f = Fixture::new();
    let (_dir, service, id) = open(&f, true);
    let mut bill = foreign(&f, &id);
    service.commit(|s| submit(s, &f, &bill)).unwrap();
    for i in 0..12 {
        add_charge(&service, &f, i);
    }
    let first = read(&service).unwrap();
    let end = first["next"].clone();
    assert_eq!(end, json!({"offset":12,"watermark":"13"}));
    let status = || {
        service
            .store_guard()
            .unwrap()
            .query_budget_status(SCOPE)
            .unwrap()
            .settled_nano
    };
    let before = status();
    assert_eq!(before, "23");
    let all = window(&service, Some(end.clone())).unwrap();
    assert_eq!(all.as_object().unwrap().len(), 4);
    assert_eq!(all["review"], "settlementWindowV1");
    assert_eq!(all["generation"], GENERATION);
    assert_eq!(all["end"], end);
    assert_eq!(all["items"].as_array().unwrap().len(), 13);
    for i in 0..12 {
        assert_eq!(all["items"][i], first["items"][i]);
    }
    assert_eq!(all["items"][12]["settlement"]["grossNanoUsd"], "28");
    for hidden in [
        "private-session",
        "verified-a",
        "signatureHex",
        "proof-7",
        &id,
    ] {
        assert!(!all.to_string().contains(hidden));
    }
    assert_eq!(status(), before);
    f.pin(true);
    assert!(window(&service, Some(end.clone())).is_err());
    f.pin(false);
    // A failed read releases the entire snapshot. A correction advances the
    // watermark but still contributes only the latest revision of that turn.
    bill["revision"] = json!(2);
    service.commit(|s| submit(s, &f, &bill)).unwrap();
    assert!(window(&service, Some(end)).is_err());
    let current = read(&service).unwrap();
    let all = window(&service, Some(current["next"].clone())).unwrap();
    assert_eq!(all["items"].as_array().unwrap().len(), 13);
    assert_eq!(all["items"][0]["revision"], "2");
    assert_eq!(all["items"][0]["receiptId"], "receipt-a");
    assert_eq!(status(), before);
    let epoch = service.capture_request_epoch(history::COMMAND).unwrap();
    let pinned = |label, generation| {
        history::read(
            &service,
            label,
            epoch,
            generation,
            Some(serde_json::from_value(current["next"].clone()).unwrap()),
            Some(history::Review::SettlementWindow),
        )
    };
    assert!(pinned("other", GENERATION).is_err());
    assert!(pinned("main", "another-profile").is_err());
    service.on_vault_locked(now_ms()).unwrap();
    assert!(pinned("main", GENERATION).is_err());
    service.on_vault_unlocked();
    assert!(pinned("main", GENERATION).is_err());
}

#[test]
fn r1958_window_requires_the_last_continuation_and_rejects_unverified_earlier_rows() {
    let f = Fixture::new();
    let (_dir, service, id) = open(&f, true);
    let fill = |range: std::ops::Range<usize>| {
        service.commit(|s| {
            for i in range {
                s.conn.execute(
                    "INSERT INTO billing_turn_statements(dispatch_id,reservation_turn_id,revision,envelope,received_at_ms)
                     VALUES(?1,?2,1,'unverified private record',109)", params![id,format!("gap-{i}")]
                ).unwrap();
            }
            Ok(())
        }).unwrap();
    };
    let get = |watermark: &str, offset: u32| {
        window(
            &service,
            Some(json!({ "watermark":watermark, "offset":offset })),
        )
    };
    fill(0..12);
    assert!(window(&service, None).is_err());
    assert!(get("12", 0).is_err());
    assert!(get("12", 12).is_err());
    service
        .commit(|s| submit(s, &f, &foreign(&f, &id)))
        .unwrap();
    assert_eq!(
        read(&service).unwrap()["items"].as_array().unwrap().len(),
        1
    );
    assert!(get("13", 12).is_err());
    fill(12..24);
    assert!(get("25", 12).is_err());
    assert!(get("25", 13).is_err());
    fill(24..48);
    assert!(get("49", 36).is_err());
    assert!(get("49", 48).is_err());
    assert!(get("49", 4294967292).is_err());
    assert_eq!(read(&service).unwrap()["unavailable"], 12);
}

#[test]
fn r1959_four_complete_pages_are_in_scope_but_a_fifth_is_never_truncated() {
    let f = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let service = OrchestrationService::open_persistent(dir.path(), GENERATION).unwrap();
    for i in 0..49 {
        add_charge(&service, &f, i);
        let count = i + 1;
        if [12, 13, 24, 25, 36, 37, 48, 49].contains(&count) {
            for offset in [12, 24, 36, 48] {
                let end = json!({"watermark": count.to_string(), "offset": offset});
                let review = window(&service, Some(end));
                if count > offset && count <= offset + 12 && count <= 48 {
                    let all = review.unwrap();
                    let items = all["items"].as_array().unwrap();
                    assert_eq!(items.len(), count);
                    assert_eq!(items[0]["receiptId"], format!("seen-{i}"));
                    assert_eq!(items[count - 1]["receiptId"], "seen-0");
                } else {
                    assert!(review.is_err(), "count={count} offset={offset}");
                }
            }
        }
    }
    // A longer history remains fully navigable one page at a time.
    let mut page = read(&service).unwrap();
    let mut seen = page["items"].as_array().unwrap().len();
    while !page["next"].is_null() {
        page = history::read(
            &service,
            "main",
            service.capture_request_epoch(history::COMMAND).unwrap(),
            GENERATION,
            Some(serde_json::from_value(page["next"].clone()).unwrap()),
            Some(history::Review::Settlement),
        )
        .unwrap();
        seen += page["items"].as_array().unwrap().len();
    }
    assert_eq!(seen, 49);
}

fn end(count: usize, offset: usize) -> history::Cursor {
    serde_json::from_value(json!({"watermark":count.to_string(),"offset":offset})).unwrap()
}

fn extended(
    svc: &OrchestrationService,
    count: usize,
    offset: usize,
) -> Result<Value, OrchestrationError> {
    history::read(
        svc,
        "main",
        svc.capture_request_epoch(history::COMMAND)?,
        GENERATION,
        Some(end(count, offset)),
        Some(serde_json::from_value(json!("settlementExtendedV1")).unwrap()),
    )
}

#[test]
fn r2046_extended_history_requires_a_private_writer_and_all_preceding_grants() {
    let f = Fixture::new();
    let (dir, owner, _) = open(&f, true);
    let observer = OrchestrationService::open_read_only(dir.path(), GENERATION).unwrap();
    for (svc, label, private, advertised) in [
        (&owner, "main", true, true),
        (&owner, "other", true, false),
        (&owner, "main", false, false),
        (&observer, "main", true, false),
    ] {
        let store = svc.store_guard().unwrap();
        let caps = store
            .build_snapshot_for_window("s".into(), label, private)
            .unwrap()
            .capabilities;
        assert_eq!(
            caps.iter().any(|c| c == "billing.settlementExtended"),
            advertised
        );
        if advertised {
            for name in ["billing.settlementWindow", "billing.settlement"] {
                assert!(caps.iter().any(|c| c == name));
            }
        }
    }
    assert!(extended(&observer, 49, 48).is_err());
}

#[test]
fn r2047_only_a_complete_fifth_through_eighth_page_can_end_the_extended_review() {
    let f = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let service = OrchestrationService::open_persistent(dir.path(), GENERATION).unwrap();
    for i in 0..97 {
        add_with_limit(&service, &f, i, 200);
        let count = i + 1;
        if [48, 49, 60, 61, 72, 73, 84, 85, 96, 97].contains(&count) {
            for offset in [36, 48, 60, 72, 84, 96] {
                let result = extended(&service, count, offset);
                if (49..=96).contains(&count) && count > offset && count <= offset + 12 {
                    let response = result.unwrap();
                    assert_eq!(response["review"], "settlementExtendedV1");
                    assert_eq!(response["end"]["offset"], offset);
                    assert_eq!(response["items"].as_array().unwrap().len(), count);
                    assert_eq!(response["items"][0]["receiptId"], format!("seen-{i}"));
                    assert_eq!(response["items"][count - 1]["receiptId"], "seen-0");
                    assert!(!response.to_string().contains("private-session"));
                } else {
                    assert!(result.is_err(), "count={count} offset={offset}");
                }
            }
        }
    }
    assert!(extended(&service, 97, 85).is_err());
    assert!(extended(&service, 96, 84).is_err());
}

#[test]
fn r2048_extended_review_drops_the_first_snapshot_and_rechecks_revocation_and_charges() {
    let f = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let service = OrchestrationService::open_persistent(dir.path(), GENERATION).unwrap();
    for i in 0..49 {
        add_charge(&service, &f, i);
    }
    let prepare = || {
        let epoch = service.capture_request_epoch(history::COMMAND).unwrap();
        history::Extended::prepare(&service, epoch, GENERATION, end(49, 48)).unwrap()
    };
    let revoked = prepare();
    f.pin(true);
    assert!(revoked.publish().is_err());
    assert!(extended(&service, 49, 48).is_err());
    f.pin(false);
    let locked = prepare();
    service.on_vault_locked(now_ms()).unwrap();
    service.on_vault_unlocked();
    assert!(locked.publish().is_err());

    let changed = prepare();
    service.commit(|s| {
        assert_eq!(s.conn.execute(
            "UPDATE fenced_turn_final_costs SET native_turn_id='another-turn' WHERE receipt_id='seen-0'", []
        ).unwrap(), 1);
        Ok(())
    }).unwrap();
    assert!(changed.publish().is_err());
    assert!(extended(&service, 49, 48).is_err());
}

#[test]
fn r2049_extended_history_rejects_a_new_revision_between_signature_and_publication() {
    let f = Fixture::new();
    let (_dir, service, id) = open(&f, true);
    let mut bill = foreign(&f, &id);
    service.commit(|s| submit(s, &f, &bill)).unwrap();
    for i in 0..48 {
        add_charge(&service, &f, i);
    }
    let epoch = service.capture_request_epoch(history::COMMAND).unwrap();
    let old = history::Extended::prepare(&service, epoch, GENERATION, end(49, 48)).unwrap();
    bill["revision"] = json!(2);
    service.commit(|s| submit(s, &f, &bill)).unwrap();
    assert!(old.publish().is_err());
    assert!(extended(&service, 49, 48).is_err());
    let current = extended(&service, 50, 48).unwrap();
    assert_eq!(current["items"].as_array().unwrap().len(), 49);
    assert_eq!(current["items"][0]["revision"], "2");
    assert_eq!(current["items"][0]["settlement"]["grossNanoUsd"], "28");
}

#[test]
fn r2050_same_watermark_keeps_live_holds_but_rejects_replaced_receipt_times() {
    let f = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let service = OrchestrationService::open_persistent(dir.path(), GENERATION).unwrap();
    for i in 0..49 {
        add_charge(&service, &f, i);
    }
    let prepare = || {
        let epoch = service.capture_request_epoch(history::COMMAND).unwrap();
        history::Extended::prepare(&service, epoch, GENERATION, end(49, 48)).unwrap()
    };
    let live = prepare();
    service.commit(|s| {
        assert!(s.conn.execute(
            "UPDATE budget_reservations SET state='unknown',settled_nano=NULL
             WHERE dispatch_id=(SELECT dispatch_id FROM fenced_turn_final_costs WHERE receipt_id='seen-0')", []
        ).unwrap() > 0);
        Ok(())
    }).unwrap();
    let latest = live.publish().unwrap();
    assert_eq!(latest["items"][48]["held"], true);
    assert_eq!(latest["items"][0]["held"], false);

    // Corrupt only this disposable ledger, keeping rowid, valid signature,
    // current charge, revision and the public projection unchanged.
    let old = prepare();
    service.commit(|s| {
        s.conn.execute_batch("DROP TRIGGER immutable_billing_statement").unwrap();
        assert_eq!(s.conn.execute(
            "UPDATE billing_turn_statements SET received_at_ms=received_at_ms+1
             WHERE dispatch_id=(SELECT dispatch_id FROM fenced_turn_final_costs WHERE receipt_id='seen-0')", []
        ).unwrap(), 1);
        Ok(())
    }).unwrap();
    assert!(old.publish().is_err());
    assert_eq!(extended(&service, 49, 48).unwrap(), latest);
}
