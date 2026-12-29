//! The arithmetic is independent of the personal login files. Exercise
//! it on all targets and reserve actual slot admission for hosted Linux.
use super::*;

fn turn(source: u8, issued: i64, covered: u128) -> Turn {
    Turn {
        source: [source; 32],
        issued,
        net: 10,
        covered,
    }
}

fn charges() -> Funding {
    BTreeMap::from([
        (3, vec![turn(1, 10, 7), turn(2, 20, 8)]),
        (4, vec![turn(3, 40, 3)]),
        (7, vec![turn(4, 80, 9)]),
    ])
}

fn signed_rows() -> Vec<Checkpoint> {
    [
        (3, 1, 10, 7),
        (3, 2, 21, 15),
        (4, 3, 43, 18),
        (7, 4, 85, 27),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (generation, source, observed, used))| Checkpoint {
        generation,
        source: [source; 32],
        revision: i64::try_from(i).unwrap() + 1,
        observed,
        issued: observed + 1,
        used,
        remaining: 100 - used,
    })
    .collect()
}

#[test]
fn r586_three_logins_one_period_have_one_cumulative_credit_and_each_contribution_once() {
    let rows = portions(charges(), &signed_rows()).unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows[0],
        json!({"credentialGeneration":"3","firstRevision":"1","revision":"2",
        "observedAtMs":21,"issuedAtMs":22,"turns":2,"netNano":"20","coveredNano":"15",
        "usedNano":"15","remainingNano":"85"})
    );
    assert_eq!(rows[1]["coveredNano"], "3");
    assert_eq!(rows[1]["usedNano"], "18");
    assert_eq!(rows[2]["coveredNano"], "9");
    assert_eq!(rows[2]["usedNano"], "27");
    assert_eq!(rows[2]["remainingNano"], "73");
}

#[test]
fn r586_equal_last_balance_cannot_hide_a_missing_version_other_dispatch_or_late_correction() {
    let mut versions = signed_rows();
    versions[0].used = 6;
    assert!(portions(charges(), &versions).is_err());
    let mut versions = signed_rows();
    versions[0].source = [2; 32];
    assert!(portions(charges(), &versions).is_err());
    let mut versions = signed_rows();
    versions.remove(2);
    assert!(portions(charges(), &versions).is_err());
    let mut bills = charges();
    bills.get_mut(&3).unwrap()[0].issued = 11;
    assert!(portions(bills, &signed_rows()).is_err());
    let mut bills = charges();
    bills.get_mut(&4).unwrap().push(turn(3, 44, 0));
    assert!(portions(bills, &signed_rows()).is_err());
    let mut bills = charges();
    bills.get_mut(&4).unwrap()[0].covered = 4;
    bills.get_mut(&7).unwrap()[0].covered = 8;
    assert!(portions(bills, &signed_rows()).is_err());
}

#[test]
fn r586_empty_bridge_requires_zero_use_and_never_creates_a_rotation_or_carries_credit() {
    let mut versions = signed_rows();
    assert!(portions(Funding::new(), &versions[..1]).is_err());
    versions[0].used = 0;
    versions[0].remaining = 100;
    versions[1].used = 0;
    versions[1].remaining = 100;
    let rows = portions(Funding::new(), &versions[..2]).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["turns"], 0);
    assert_eq!(rows[0]["coveredNano"], "0");
    let mut free = turn(1, 10, 0);
    free.net = 0;
    assert!(portions(BTreeMap::from([(3, vec![free])]), &versions[..1]).is_err());
    versions[2].used = 0;
    versions[2].remaining = 100;
    assert!(portions(Funding::new(), &versions[..3]).is_err());
    assert!(portions(Funding::new(), &[]).is_err());
    let mut versions = signed_rows();
    versions[3].generation = 3;
    assert!(portions(charges(), &versions).is_err());
}

#[test]
fn r586_duplicate_versions_missing_generation_and_arithmetic_overflow_fail_closed() {
    let mut versions = signed_rows();
    versions.push(signed_rows().remove(1));
    assert!(portions(charges(), &versions).is_err());
    let mut charges = charges();
    charges.get_mut(&3).unwrap()[1].net = u128::MAX;
    assert!(portions(charges, &signed_rows()).is_err());
    let mut versions = signed_rows();
    versions[0].used = u128::MAX;
    versions[1].used = u128::MAX;
    let charges = BTreeMap::from([(3, vec![turn(1, 10, u128::MAX), turn(2, 20, 1)])]);
    assert!(portions(charges, &versions[..2]).is_err());
}

fn report() -> Value {
    json!({
        "identity":{"provider":"claude-code","issuer":"test","keyId":"test-issuer",
        "instance":"provider-desktop","account":"subscriber","generation":3,"proofId":"third"},
        "profileGeneration":"generation-a","dispatchId":"original","planId":"monthly","reportId":"plan-1",
        "revision":1,"currency":"USD","cycleStartMs":0,"cycleEndMs":100,"observedAtMs":10,
        "issuedAtMs":11,"grantedNano":"100","usedNano":"7","remainingNano":"93"
    })
}

#[test]
fn r586_revision_stream_requires_an_exact_scope_constant_grant_and_monotonic_evidence() {
    let read = |raw| serde_json::from_value::<Balance>(raw).unwrap();
    let old = read(report());
    let mut raw = report();
    raw["identity"]["generation"] = json!(4);
    raw["identity"]["proofId"] = json!("successor");
    raw["revision"] = json!(2);
    raw["observedAtMs"] = json!(30);
    raw["issuedAtMs"] = json!(31);
    let last = read(raw);
    let first = Checkpoint::new(&last, &old, 1, None).unwrap();
    assert!(Checkpoint::new(&last, &last, 2, Some(&first)).is_ok());
    assert!(Checkpoint::new(&last, &last, 1, None).is_err());
    assert!(Checkpoint::new(&last, &old, 2, None).is_err());
    for key in ["issuer", "provider", "keyId", "account", "instance"] {
        let mut changed = report();
        changed["identity"][key] = json!("another");
        assert!(
            Checkpoint::new(&last, &read(changed), 1, None).is_err(),
            "{key}"
        );
    }
    for key in [
        "profileGeneration",
        "planId",
        "reportId",
        "currency",
        "grantedNano",
    ] {
        let mut changed = report();
        changed[key] = json!("different");
        assert!(
            Checkpoint::new(&last, &read(changed), 1, None).is_err(),
            "{key}"
        );
    }
    for key in ["cycleStartMs", "cycleEndMs"] {
        let mut changed = report();
        changed[key] = json!(17);
        assert!(
            Checkpoint::new(&last, &read(changed), 1, None).is_err(),
            "{key}"
        );
    }
    for mut prior in signed_rows().into_iter().skip(2) {
        prior.generation = 3;
        assert!(Checkpoint::new(&last, &last, 2, Some(&prior)).is_err());
    }
}

#[test]
fn r586_independent_period_consent_and_redacted_audit_bind_each_split_even_at_equal_totals() {
    fn periods(rows: Vec<Value>) -> Periods {
        Periods {
            shared: 1,
            revisions: 4,
            rows: vec![json!({"startMs":0,"endMs":100,"portions":rows})],
        }
    }
    let rows = portions(charges(), &signed_rows()).unwrap();
    let offer = periods(rows.clone());
    let review = offer.extend("previous", &[1; 32]);
    let mut other = rows;
    other[0]["netNano"] = json!("21");
    other[1]["netNano"] = json!("9");
    assert_ne!(review, periods(other).extend("previous", &[1; 32]));
    let (mut choice, mut response, mut audit) = (
        json!({}),
        json!({"boundary":{"receipt":{"reports":1}}}),
        json!({}),
    );
    offer.bind(&review, &mut choice, &mut response, &mut audit);
    assert_eq!(choice["includeSharedCycles"], true);
    assert_eq!(choice["cycleConsents"][0]["startMs"], 0);
    assert_eq!(choice["cycleConsents"][0]["endMs"], 100);
    assert_eq!(choice["cycleConsents"][0]["confirmed"], true);
    assert_eq!(
        response["boundary"]["receipt"],
        json!({"reports":1,"sharedCycles":1,"revisions":4})
    );
    assert_eq!(
        audit["cycleReviews"][0],
        choice["cycleConsents"][0]["review"]
    );
    assert_eq!(
        audit["cycleReviews"][0],
        response["boundary"]["cycleReviews"][0]["review"]
    );
    assert!(!audit.to_string().contains("credentialGeneration"));
    assert!(!choice.to_string().contains("usedNano"));
}

#[test]
fn r586_historical_revision_lookup_checks_index_signature_revocation_and_bound_dispatch() {
    use crate::orchestration::{billing_identity as trust, store::OrchestrationStore};
    use ed25519_dalek::{Signer, SigningKey};
    use rusqlite::params;
    struct Restore(Option<String>);
    impl Drop for Restore {
        fn drop(&mut self) {
            trust::TEST_ISSUERS.with(|active| *active.borrow_mut() = self.0.take());
        }
    }
    let _restore = Restore(trust::TEST_ISSUERS.with(|active| active.take()));
    let key = SigningKey::from_bytes(&[56; 32]);
    let pin = |revoked: bool| {
        trust::TEST_ISSUERS.with(|active| {
            *active.borrow_mut() = Some(
                json!([{
                    "issuer":"test","keyId":"test-issuer","provider":"claude-code",
                    "publicKeyHex":hex::encode(key.verifying_key().as_bytes()),
                    "minimumGeneration":3,"revoked":revoked,"revokedInstances":[]
                }])
                .to_string(),
            )
        });
    };
    pin(false);
    let store = OrchestrationStore::open_in_memory("generation-a").unwrap();
    let item: Balance = serde_json::from_value(report()).unwrap();
    let cycle = item.cycle();
    let insert =
        |revision: i64, raw: Value, wrong: bool| {
            let payload = raw.to_string();
            let mut sig = key
                .sign(&[trust::SUBSCRIPTION_DOMAIN, payload.as_bytes()].concat())
                .to_bytes();
            if wrong {
                sig[0] ^= 1;
            }
            let envelope = json!({"payload":payload,"signatureHex":hex::encode(sig)}).to_string();
            store.conn.execute(
            "INSERT INTO billing_subscription_balances(profile_generation,series_ref,cycle_ref,
            cycle_start_ms,cycle_end_ms,revision,envelope,received_at_ms)
            VALUES('generation-a',?1,?2,0,100,?3,?4,15)",
            params![item.series(),cycle,revision,envelope]
        ).unwrap();
        };
    insert(1, report(), false);
    let mut later = report();
    later["revision"] = json!(3);
    insert(3, later.clone(), true);
    insert(4, later, false);
    let read = |revision| ledger::capture_revision(&store, &cycle, revision);
    let first = read(1).unwrap().authenticate().unwrap();
    assert!(
        first.check(&store).is_err(),
        "a valid signature is not proof of a dispatch"
    );
    assert!(read(2).is_err());
    assert!(read(3).unwrap().authenticate().is_err());
    assert!(read(4).unwrap().authenticate().is_err());
    pin(true);
    assert!(read(1).unwrap().authenticate().is_err());
}
