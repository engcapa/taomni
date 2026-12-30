//! Unit tests of the same transaction records used by provider selection.
//! No credential file, process or external service is used here.
use super::*;
use crate::orchestration::{
    billing_identity::{Identity, TEST_ISSUERS},
    provider_accounts::{event, persist},
};
use uuid::Uuid;

const PROVIDER: &str = "claude-code";

fn trust(min: i64, revoked: bool) {
    TEST_ISSUERS.with(|slot|{
        *slot.borrow_mut()=Some(json!([{
            "issuer":"fixture","provider":PROVIDER,"keyId":"fixed",
            "publicKeyHex":hex::encode(ed25519_dalek::SigningKey::from_bytes(&[21;32]).verifying_key().as_bytes()),
            "minimumGeneration":min,"revoked":revoked,"revokedInstances":[]
        }]).to_string());
    });
}

fn login(i: usize) -> Login {
    Login {
        identity: Identity {
            issuer: "fixture".into(),
            provider: PROVIDER.into(),
            key_id: "fixed".into(),
            account: "private-account".into(),
            instance: "private-instance".into(),
            generation: i as i64 + 1,
            proof_id: format!("private-proof-{i}"),
        },
        witness: hash(&json!(["witness", i])),
        slot: (i > 0).then(|| format!("private-slot-{i}")),
        ceiling: None,
    }
}

struct History {
    s: OrchestrationStore,
    logins: Vec<Login>,
    claims: Vec<i64>,
}

impl Drop for History {
    fn drop(&mut self) {
        TEST_ISSUERS.with(|slot| *slot.borrow_mut() = None);
    }
}

fn current(login: &Login) -> Selection {
    Selection {
        profile: "g".into(),
        revision: Uuid::new_v4().to_string(),
        login: login.clone(),
        suspended: false,
        rotation: None,
    }
}

impl History {
    fn new(n: usize) -> Self {
        trust(1, false);
        let s = OrchestrationStore::open_in_memory("g").unwrap();
        let logins = (0..n).map(login).collect::<Vec<_>>();
        let mut claims = Vec::new();
        let mut revision = None;
        for (i, item) in logins.iter().enumerate() {
            let start = 100 * (i as i64 + 1);
            if i > 0 {
                let mut chosen = current(&logins[i - 1]);
                chosen.rotation = Some(Rollover {
                    at_ms: start,
                    next: item.clone(),
                    expires: start + 100,
                    window_start: None,
                    series: None,
                });
                persist(&s, &chosen, start - 20, true).unwrap();
                let seq = event(&s, PROVIDER, "provider.rotation_scheduled", start - 20).unwrap();
                scheduled(
                    &s,
                    &chosen,
                    revision,
                    &hash(&json!(["approved", i])),
                    start - 20,
                    seq,
                )
                .unwrap();
                let pending = Pending::from_selection(&chosen);
                let after = current(item);
                persist(&s, &after, start + 2, true).unwrap();
                let seq = event(&s, PROVIDER, "provider.rotation_applied", start + 2).unwrap();
                pending.complete(&s, &after, start + 2, seq).unwrap();
                revision = Some(after.revision);
            }
            let seq = s
                .append_event(
                    Some("run"),
                    &format!("d-{i}"),
                    2,
                    "dispatch.claimed",
                    &json!({"fixture":i}),
                    start + 10,
                )
                .unwrap();
            claims.push(seq as i64);
        }
        Self { s, logins, claims }
    }

    fn spans(&self) -> Vec<Span<'_>> {
        self.logins
            .iter()
            .enumerate()
            .map(|(i, login)| Span {
                login,
                first: 110 + 100 * i as i64,
                last: 160 + 100 * i as i64,
                first_claim: self.claims[i],
                last_claim: self.claims[i],
            })
            .collect()
    }

    fn inspect(&self) -> Result<Chain> {
        review(&self.s, &self.spans(), self.logins.len() as i64 * 100 + 90)
    }

    fn sql(&self, query: &str) {
        assert!(self.s.conn.execute(query, []).unwrap() > 0, "{query}");
    }
}

#[test]
fn r556_three_generations_follow_both_original_schedules_and_actual_activation_times() {
    for size in [2, 3, 8] {
        let h = History::new(size);
        let result = h.inspect().unwrap();
        assert_eq!(result.periods.len(), size);
        assert_eq!(result.periods[0].scheduled, None);
        assert_eq!(result.periods[0].activated, None);
        assert_eq!(result.periods[0].expires, 200);
        assert_eq!(result.periods[1].scheduled, Some(180));
        assert_eq!(result.periods[1].activated, Some(202));
        assert_eq!(result.periods[1].expires, 300);
        assert_eq!(result.digest, h.inspect().unwrap().digest);
        let raw: String =
            h.s.conn
                .query_row(
                    "SELECT group_concat(value_json) FROM settings
        WHERE key GLOB 'provider.rotation.*'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
        for private in [
            "private-account",
            "private-instance",
            "private-slot",
            "private-proof",
            "witness",
        ] {
            assert!(!raw.contains(private), "{private}");
        }
        h.s.append_event(
            None,
            "codex",
            1,
            "provider.account_selected",
            &json!({"provider":"codex"}),
            1,
        )
        .unwrap();
        assert_eq!(result.digest, h.inspect().unwrap().digest);
    }
    assert!(History::new(1).inspect().is_err());
    assert!(History::new(9).inspect().is_err());
}

#[test]
fn r556_older_events_and_changed_receipts_cannot_imply_a_login_handoff() {
    for query in [
        "DELETE FROM settings WHERE key GLOB 'provider.rotation.schedule.v1.*' AND updated_at=180",
        "DELETE FROM settings WHERE key GLOB 'provider.rotation.applied.v1.*' AND updated_at=302",
        "UPDATE settings SET value_json=json_set(value_json,'$.approval','wrong') WHERE key GLOB 'provider.rotation.schedule.v1.*'",
        "UPDATE settings SET value_json=json_set(value_json,'$.previous',NULL) WHERE key GLOB 'provider.rotation.schedule.v1.*' AND updated_at=280",
        "UPDATE settings SET value_json=json_set(value_json,'$.at',202) WHERE key GLOB 'provider.rotation.applied.v1.*' AND updated_at=302",
        "UPDATE settings SET updated_at=303 WHERE key GLOB 'provider.instance.v1.*'",
        "UPDATE settings SET value_json=json_set(value_json,'$.suspended',json('true')) WHERE key GLOB 'provider.choice.v1.*'",
        "UPDATE settings SET value_json=json_set(value_json,'$.profile','another') WHERE key GLOB 'provider.choice.v1.*'",
        "UPDATE events SET created_at=201 WHERE event_type='provider.rotation_applied' AND created_at=202",
        "UPDATE events SET event_type='provider.rotation_cancelled' WHERE event_type='provider.rotation_scheduled'",
        "UPDATE events SET event_type='provider.rotation_blocked' WHERE event_type='provider.rotation_applied'",
        "UPDATE events SET projection_json='{}' WHERE event_type='provider.rotation_applied'",
        "DELETE FROM events WHERE event_type='provider.rotation_scheduled'",
    ] {
        let h = History::new(3);
        h.sql(query);
        assert!(h.inspect().is_err(), "{query}");
    }
}

#[test]
fn r556_manual_a_b_a_and_reselecting_the_same_identity_do_not_restore_an_old_approval() {
    let h = History::new(3);
    let live = &h.logins[2];
    let original = super::super::super::chosen(&h.s, PROVIDER)
        .unwrap()
        .unwrap();
    for login in [&login(4), live] {
        persist(&h.s, &current(login), 370, true).unwrap();
        event(&h.s, PROVIDER, "provider.account_selected", 370).unwrap();
    }
    assert!(h.inspect().is_err());
    // Copying the old selection back still leaves the intervening events.
    persist(&h.s, &original, 302, true).unwrap();
    assert!(h.inspect().is_err());
    let h = History::new(2);
    let mut pending = current(&h.logins[1]);
    pending.rotation = Some(Rollover {
        at_ms: 300,
        next: login(2),
        expires: 400,
        window_start: None,
        series: None,
    });
    persist(&h.s, &pending, 270, true).unwrap();
    assert!(h.inspect().is_err());
}

#[test]
fn r556_paid_claims_and_signed_observations_cannot_cross_the_credential_window() {
    let h = History::new(3);
    for scenario in 0..7 {
        let mut claims = h.spans();
        match scenario {
            0 => claims[0].last = 200,
            1 => claims[1].first = 201,
            2 => claims[1].last = 300,
            3 => claims[2].first = 301,
            4 => claims[2].last = 391,
            5 => claims[0].last_claim = h.claims[1],
            _ => claims[2].first_claim = h.claims[0],
        }
        assert!(review(&h.s, &claims, 390).is_err(), "{scenario}");
    }
    assert!(review(&h.s, &h.spans(), 400).is_err());
    assert!(review(&h.s, &h.spans()[..2], 390).is_err());
    assert!(review(&h.s, &[h.spans().remove(0), h.spans().remove(2)], 390).is_err());
}

#[test]
fn r556_generation_forks_revoked_issuers_and_reused_slots_are_ineligible() {
    for scenario in 0..11 {
        let mut h = History::new(3);
        let first = h.logins[0].clone();
        let second = &mut h.logins[1];
        match scenario {
            0 => second.identity.key_id = "unknown".into(),
            1 => second.identity.instance = "other".into(),
            2 => second.identity.account = "lookalike".into(),
            3 => second.identity.generation = 1,
            4 => second.identity.proof_id = first.identity.proof_id,
            5 => second.witness = first.witness,
            6 => second.slot = None,
            7 => second.slot = Some("private-slot-2".into()),
            8 => second.identity.proof_id = "another-source".into(),
            9 => trust(2, false),
            _ => trust(1, true),
        }
        assert!(h.inspect().is_err(), "{scenario}");
    }
}

#[test]
fn r556_a_pre_upgrade_schedule_never_gets_a_backfilled_approval_record() {
    let h = History::new(1);
    let pending = Pending::from_selection(&current(&h.logins[0]));
    let result = current(&login(1));
    pending.complete(&h.s, &result, 202, 3).unwrap();
    let count: i64 =
        h.s.conn
            .query_row(
                "SELECT COUNT(*) FROM settings WHERE key GLOB 'provider.rotation.*'",
                [],
                |r| r.get(0),
            )
            .unwrap();
    assert_eq!(count, 0);
}
