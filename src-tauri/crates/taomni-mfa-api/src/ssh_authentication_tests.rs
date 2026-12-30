use super::*;

const NOW: i64 = 1_800_000_001_000;

fn binding() -> Binding {
    Binding {
        account_id: "e12656eb-c68a-4f00-a826-c898665f5147".into(),
        issuer: format!("Taomni SSH SHA256:{}", "A".repeat(43)),
        account_name: "release@review.invalid:22".into(),
        operation_id: "b8a47a61-0b98-4c0b-8ed2-cf60ed71103b".into(),
        round_id: "33c746fc-1b75-4bc6-a761-47cc68a45355".into(),
        context_digest: "b".repeat(64),
        issued_at_ms: NOW,
        expires_at_ms: NOW + 20_000,
        window: (NOW / WINDOW_MS) as u64,
    }
}

fn pair() -> (Recipient, Request) {
    let (recipient, wire) = Recipient::create(binding(), NOW).unwrap();
    (recipient, serde_json::from_value(wire).unwrap())
}

#[test]
fn r746_only_the_original_pending_recipient_opens_the_private_answer() {
    let (recipient, request) = pair();
    let envelope = request.seal(Zeroizing::new("019876".into()), NOW).unwrap();
    let wire = serde_json::to_value(&envelope).unwrap();
    assert_eq!(wire.as_object().unwrap().len(), 2);
    assert!(wire["encapsulation"].is_array() && wire["body"].is_array());
    let (another, _) = pair();
    assert!(
        another
            .open(serde_json::from_value(wire).unwrap(), NOW)
            .is_none()
    );
    let secret = recipient.open(envelope, NOW + 1).unwrap();
    assert!(secret.as_bytes() == b"019876");
}

#[test]
fn r746_changed_round_or_grant_and_crossed_time_boundary_never_reach_the_driver() {
    for field in ["round", "context", "account", "expired", "window"] {
        let (recipient, mut request) = pair();
        let mut now = NOW;
        match field {
            "round" => request.binding.round_id = "d6e53222-a547-45f7-8392-192ad277bc74".into(),
            "context" => request.binding.context_digest = "d".repeat(64),
            "account" => request.binding.account_name = "other@review.invalid:22".into(),
            "expired" => now = request.binding.expires_at_ms,
            "window" => now += WINDOW_MS,
            _ => unreachable!(),
        }
        let answer = request.seal(Zeroizing::new("000001".into()), NOW).unwrap();
        assert!(recipient.open(answer, now).is_none());
    }
}

#[test]
fn r746_unknown_fields_invalid_identity_clock_and_answers_are_rejected() {
    let (_, mut wire) = Recipient::create(binding(), NOW).unwrap();
    wire["binding"]["code"] = "extra".into();
    assert!(serde_json::from_value::<Request>(wire).is_err());
    let (_, mut request) = pair();
    request.recipient.clear();
    assert!(!request.valid_at(NOW));
    for bad in ["", "12345", "1234567", "12345\n", "1 1234", "12345X"] {
        assert!(pair().1.seal(Zeroizing::new(bad.into()), NOW).is_none());
    }
    let mut b = binding();
    assert!(!b.valid_at(NOW - 1));
    b.expires_at_ms = NOW + REVIEW_MS;
    assert!(!b.valid_at(NOW + 27_000));
    assert!(!b.valid_at(NOW + 29_000));
    b.account_id.make_ascii_uppercase();
    assert!(!b.valid_at(NOW));
    b.expires_at_ms = i64::MAX;
    assert!(!b.valid_at(i64::MIN));
}
