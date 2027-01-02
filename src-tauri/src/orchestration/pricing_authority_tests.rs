//! Offline authority fixtures. Test keys never enter a production build.
use super::*;
use crate::orchestration::usage_ledger::cache_write::Basis;
use ed25519_dalek::{Signer, SigningKey};
use serde_json::{Value, json};
const SOURCE: &str = "https://rates.example.invalid/feed";

struct Fixture(SigningKey);
impl Fixture {
    fn new() -> Self {
        let fixture = Self(SigningKey::from_bytes(&[37; 32]));
        fixture.pin(1, false);
        fixture
    }
    fn pin(&self, floor: i64, revoked: bool) {
        TEST_PIN.with(|slot|*slot.borrow_mut()=Some(json!({
            "issuer":"fixture","endpoint":SOURCE,"publicKeyHex":hex::encode(self.0.verifying_key().as_bytes()),
            "keyId":"fixture-1","minimumSequence":floor,"revoked":revoked
        }).to_string()));
    }
    fn body(&self, sequence: i64, price: u64) -> Vec<u8> {
        let payload = json!({
            "issuer":"fixture","keyId":"fixture-1","endpoint":SOURCE,
            "sequence":sequence,"validFromMs":100,"validUntilMs":600,
            "rates":[{"modelId":"model","pricingVersion":format!("signed:fixture:{sequence}"),
                "currency":"USD","inputNanoPerToken":price,"outputNanoPerToken":17}]
        })
        .to_string();
        let signature = self.0.sign(&[DOMAIN, payload.as_bytes()].concat());
        json!({"payload":payload,"signatureHex":hex::encode(signature.to_bytes())})
            .to_string()
            .into_bytes()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        TEST_PIN.with(|slot| *slot.borrow_mut() = None);
    }
}

#[test]
fn r52_signed_reference_bound_to_window_source_version_and_active_key() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("pricing.sqlite");
    let mut s = OrchestrationStore::open(&db, "g").unwrap();
    let f = Fixture::new();
    let body = f.body(2, 11);
    for (source, at) in [(SOURCE, 99), (SOURCE, 600), ("https://other.invalid/", 180)] {
        assert!(s.publish_price_response(source, &body, at).is_err());
    }
    let mut changed: Value = serde_json::from_slice(&body).unwrap();
    changed["payload"] = json!(changed["payload"].as_str().unwrap().replace("11", "10"));
    assert!(
        s.publish_price_response(SOURCE, changed.to_string().as_bytes(), 180)
            .is_err()
    );
    let (version, count) = s.publish_price_response(SOURCE, &body, 200).unwrap();
    assert_eq!(count, 1);
    assert!(
        s.conn
            .execute("DELETE FROM signed_price_receipts", [])
            .is_err()
    );
    assert!(
        s.conn
            .execute("UPDATE signed_price_receipts SET sequence=1", [])
            .is_err()
    );
    let initial = s.latest_pricing_snapshot();
    assert!(initial.is_verified());
    assert!(initial.reference_rate_at("model", 199).is_none());
    assert!(initial.reference_rate_at("model-variant", 201).is_none());
    assert!(initial.reference_rate_at("model", 600).is_none());
    assert!(
        s.publish_price_response(SOURCE, &f.body(1, 2), 300)
            .is_err()
    );
    assert!(
        s.publish_price_response(SOURCE, &f.body(2, 19), 300)
            .is_err()
    );
    assert!(s.publish_price_response(SOURCE, b"[]", 300).is_err());
    let unsigned =
        serde_json::to_vec(&super::super::pricing_table::default_pricing_rates()).unwrap();
    assert!(
        s.publish_price_response("https://other.invalid/", &unsigned, 300)
            .is_err()
    );
    assert_eq!(s.latest_pricing_snapshot().window_id, initial.window_id);
    s.publish_price_response(SOURCE, &body, 310).unwrap();
    s.publish_price_response(SOURCE, &f.body(3, 13), 320)
        .unwrap();
    drop(s);
    let s = OrchestrationStore::open(&db, "g").unwrap();
    let price = || {
        s.reference_cost_at(
            &version,
            initial.window_id,
            "model",
            201,
            [1, 0, 0, 0, 1, 0],
            Basis::Total,
        )
        .and_then(|cost| cost.amount())
    };
    assert_eq!(price(), Some(28));
    assert_eq!(
        s.reference_cost_at(
            &version,
            None,
            "model",
            201,
            [1, 0, 0, 0, 1, 0],
            Basis::Total
        ),
        None
    );
    f.pin(3, false);
    assert_eq!(price(), None);
    assert!(s.latest_pricing_snapshot().is_verified());
    f.pin(1, true);
    assert_eq!(price(), None);
    assert!(!s.latest_pricing_snapshot().is_verified());
    let replacement = Fixture(SigningKey::from_bytes(&[36; 32]));
    replacement.pin(1, false);
    assert!(!s.latest_pricing_snapshot().is_verified());
}

#[test]
fn r52_signed_publication_rolls_back_on_receipt_failure() {
    let f = Fixture::new();
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    s.conn
        .execute_batch(
            "CREATE TRIGGER reject_receipt BEFORE INSERT ON signed_price_receipts
        BEGIN SELECT RAISE(ABORT,'fixture'); END;",
        )
        .unwrap();
    assert!(
        s.publish_price_response(SOURCE, &f.body(1, 12), 200)
            .is_err()
    );
    for table in [
        "usage_pricing_table",
        "usage_pricing_current",
        "usage_pricing_windows",
        "signed_price_receipts",
    ] {
        let count = s
            .conn
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap();
        assert_eq!(count, 0);
    }
}

#[path = "pricing_lifetime_tests.rs"]
mod lifetimes;

#[path = "pricing_responses_tests.rs"]
pub(in crate::orchestration) mod responses;

#[path = "pricing_receipt_recovery_tests.rs"]
mod restore;

#[path = "pricing_receipt_batch_tests.rs"]
mod batch;

#[path = "pricing_receipt_singular_tests.rs"]
mod singular;

// A disposable signed flat price shared by the original model receipt
// accounting regression. Keep the issuer pin alive until settlement.
pub(in crate::orchestration) struct FlatModelQuote(Fixture);

impl FlatModelQuote {
    pub(in crate::orchestration) fn new() -> Self {
        Self(Fixture::new())
    }

    pub(in crate::orchestration) fn publish(
        &self,
        store: &mut OrchestrationStore,
        model: &str,
        at: i64,
    ) {
        let payload = json!({
            "issuer":"fixture","keyId":"fixture-1","endpoint":SOURCE,
            "sequence":1,"validFromMs":at-1_000,"validUntilMs":at+120_000,
            "rates":[{"modelId":model,"pricingVersion":"signed:fixture:1",
                "currency":"USD","inputNanoPerToken":1,"outputNanoPerToken":2}]
        })
        .to_string();
        let signature = self.0.0.sign(&[DOMAIN, payload.as_bytes()].concat());
        let raw = json!({"payload":payload,"signatureHex":hex::encode(signature.to_bytes())});
        store
            .publish_price_response(SOURCE, raw.to_string().as_bytes(), at)
            .unwrap();
    }
}
