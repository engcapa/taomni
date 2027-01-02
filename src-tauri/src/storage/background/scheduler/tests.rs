use super::*;
use serde_json::json;

const NOTES: Uuid = Uuid::from_u128(1);
const MFA: Uuid = Uuid::from_u128(2);
const MANUAL: Uuid = Uuid::from_u128(3);
const LINKED: Uuid = Uuid::from_u128(4);
const OTHER: Uuid = Uuid::from_u128(5);
const MS: Duration = Duration::from_millis(1);

fn schedule(now: Instant) -> Scheduler {
    let mut scheduler = Scheduler::default();
    let sources = BTreeMap::from([
        (
            NOTES,
            Source {
                scope: Scope::Notes,
                automatic: true,
            },
        ),
        (
            MFA,
            Source {
                scope: Scope::Totp,
                automatic: true,
            },
        ),
        (
            MANUAL,
            Source {
                scope: Scope::Files,
                automatic: false,
            },
        ),
        (
            LINKED,
            Source {
                scope: Scope::Files,
                automatic: true,
            },
        ),
        (
            OTHER,
            Source {
                scope: Scope::Files,
                automatic: true,
            },
        ),
    ]);
    scheduler.reconcile(&sources, now);
    assert_eq!(scheduler.due(now).len(), 5);
    for id in sources.keys() {
        assert!(scheduler.begin(*id, now, false));
        scheduler.finish(*id, now, None);
    }
    scheduler
}

fn send(s: &mut Scheduler, now: Instant, label: &str, value: serde_json::Value) -> Vec<Uuid> {
    s.hint(now, label, serde_json::from_value(value).unwrap(), |id| {
        id == LINKED
    })
    .unwrap()
}

#[test]
fn adaptive_deadlines() {
    let at = Instant::now();
    let mut s = schedule(at);
    assert_eq!(s.wait(at), Some(seconds(30)));
    assert_eq!(s.deadline(MANUAL, at), Some(at + seconds(90)));
    let mut slot = Slot::default();
    slot.finish(at, None);
    assert_eq!(
        slot.interval(at + seconds(300) - MS, true, false, false),
        seconds(30)
    );
    assert_eq!(
        slot.interval(at + seconds(300), true, false, false),
        seconds(60)
    );
    slot.change = Some(at);
    assert_eq!(
        slot.interval(at + seconds(30) - MS, true, true, false),
        seconds(5)
    );
    assert_eq!(
        slot.interval(at + seconds(30), true, true, false),
        seconds(120)
    );
    assert_eq!(
        slot.interval(at + seconds(30) + MS, true, false, false),
        seconds(30)
    );
    assert_eq!(
        slot.interval(at + seconds(30) + MS, true, false, true),
        seconds(15)
    );
    assert_eq!(
        slot.interval(at + seconds(30) + MS, false, false, true),
        seconds(90)
    );
    send(
        &mut s,
        at,
        "main",
        json!({"reason":"activity","scope":"notes"}),
    );
    assert!(s.due(at + seconds(15) - MS).is_empty());
    assert_eq!(s.due(at + seconds(15)), vec![NOTES]);
    assert_eq!(
        s.deadline(NOTES, at + seconds(60) - MS),
        Some(at + seconds(15))
    );
    assert_eq!(s.deadline(NOTES, at + seconds(60)), Some(at + seconds(30)));
    send(
        &mut s,
        at + seconds(60),
        "main",
        json!({"reason":"window","visibility":"hidden"}),
    );
    assert_eq!(s.deadline(NOTES, at + seconds(60)), Some(at + seconds(120)));
    send(
        &mut s,
        at + seconds(60),
        "notes-1",
        json!({"reason":"window","visibility":"visible"}),
    );
    assert_eq!(s.deadline(NOTES, at + seconds(60)), Some(at + seconds(30)));
    s.forget("notes-1");
    assert_eq!(s.deadline(NOTES, at + seconds(60)), Some(at + seconds(120)));
    s.forget("main");
    assert_eq!(s.deadline(NOTES, at + seconds(60)), Some(at + seconds(30)));
}

#[test]
fn dirty_during_pass() {
    let at = Instant::now();
    let mut s = schedule(at);
    send(
        &mut s,
        at,
        "main",
        json!({"reason":"window","visibility":"hidden"}),
    );
    for i in 0..12 {
        let now = at + Duration::from_millis(i * 100);
        assert_eq!(
            send(&mut s, now, "main", json!({"changed":"notes"})),
            vec![NOTES]
        );
        assert_eq!(s.deadline(NOTES, now), Some(at + BATCH));
        assert!(s.due(now).is_empty());
    }
    assert!(s.due(at + BATCH - MS).is_empty());
    assert_eq!(s.due(at + BATCH), vec![NOTES]);
    assert!(s.begin(NOTES, at + BATCH, false));
    let again = at + BATCH + MS;
    send(
        &mut s,
        again,
        "main",
        json!({"changed":"notes","reason":"saved"}),
    );
    s.finish(NOTES, again + MS, None);
    assert!(s.due(again + BATCH - MS).is_empty());
    assert_eq!(s.due(again + BATCH), vec![NOTES]);
    assert!(s.begin(NOTES, again + BATCH, false));
    s.finish(NOTES, again + BATCH, None);
    assert_eq!(s.wait(again + BATCH), Some(seconds(5)));
    assert_eq!(s.deadline(MFA, again + BATCH), Some(at + seconds(120)));
    assert_eq!(
        send(
            &mut s,
            again + BATCH,
            "main",
            json!({"reason":"saved","scope":"files"})
        ),
        vec![LINKED]
    );
    assert_eq!(s.due(again + BATCH + BATCH), vec![LINKED]);
    s.busy(LINKED, again + BATCH + BATCH);
    assert_eq!(s.wait(again + BATCH + BATCH), Some(seconds(1)));
}

#[test]
fn retry_isolation() {
    let at = Instant::now();
    let mut s = schedule(at);
    let mut now = at + seconds(300);
    for (code, delay) in [
        ("NETWORK", 10),
        ("RESULT_UNKNOWN", 20),
        ("TIMEOUT", 40),
        ("SYNC_PENDING", 60),
        ("NETWORK", 60),
    ] {
        assert!(s.begin(NOTES, now, false));
        s.finish(NOTES, now, Some(code));
        send(&mut s, now, "main", json!({"changed":"notes"}));
        assert_eq!(s.deadline(NOTES, now), Some(now + seconds(delay)));
        now += seconds(delay);
        assert!(!s.begin(NOTES, now - MS, false));
        assert!(s.due(now).contains(&MFA));
    }
    assert!(s.begin(NOTES, now, false));
    s.finish(NOTES, now, None);
    s.finish(NOTES, now, Some("NETWORK"));
    assert_eq!(s.deadline(NOTES, now), Some(now + seconds(10)));
    s.finish(MFA, now, Some("VAULT_LOCKED"));
    send(&mut s, now, "main", json!({"reason":"unlock"}));
    assert_eq!(s.deadline(MFA, now), Some(now));
    assert_eq!(s.deadline(NOTES, now), Some(now + seconds(10)));
    assert!(s.begin(MFA, now, false));
    s.finish(MFA, now, Some("AUTH_REQUIRED"));
    send(&mut s, now, "main", json!({"reason":"resume"}));
    assert_eq!(s.deadline(MFA, now), Some(now + seconds(90)));
    send(&mut s, now, "main", json!({"reason":"offline"}));
    assert!(s.due(now + seconds(1)).is_empty());
    assert!(s.wait(now).is_none());
    send(&mut s, now + seconds(1), "main", json!({"reason":"online"}));
    assert!(s.begin(NOTES, now + seconds(1), false));
    s.finish(NOTES, now + seconds(1), Some("SYNC_AGAIN"));
    assert_eq!(s.deadline(NOTES, now + seconds(1)), Some(now + seconds(3)));
    s.defer(NOTES, now + seconds(70));
    send(
        &mut s,
        now + seconds(3),
        "main",
        json!({"reason":"retry","sourceId": NOTES}),
    );
    assert_eq!(s.deadline(NOTES, now + seconds(3)), Some(now + seconds(70)));
}

#[test]
fn modules_and_focus_are_scoped_and_coalesced_but_saves_are_never_swallowed() {
    let at = Instant::now();
    let mut s = schedule(at);
    send(
        &mut s,
        at,
        "main",
        json!({"reason":"module","scope":"notes"}),
    );
    assert_eq!(s.due(at), vec![NOTES]);
    assert!(s.begin(NOTES, at, false));
    s.finish(NOTES, at, None);
    send(
        &mut s,
        at + MS,
        "notes-1",
        json!({"reason":"module","scope":"notes"}),
    );
    assert!(s.due(at + MS).is_empty());
    send(
        &mut s,
        at + MS,
        "main",
        json!({"reason":"saved","scope":"notes"}),
    );
    assert!(s.begin(NOTES, at + MS + BATCH, false));
    s.finish(NOTES, at + MS + BATCH, None);
    send(
        &mut s,
        at + DEDUP - MS,
        "main",
        json!({"reason":"module","scope":"notes"}),
    );
    assert!(s.due(at + DEDUP - MS).is_empty());
    send(
        &mut s,
        at + DEDUP,
        "main",
        json!({"reason":"module","scope":"notes"}),
    );
    assert_eq!(s.due(at + DEDUP), vec![NOTES]);
    let later = at + seconds(3600);
    send(&mut s, later, "main", json!({"reason":"resume"}));
    assert_eq!(s.due(later).len(), 5);
    for id in s.due(later) {
        assert!(s.begin(id, later, false));
        s.finish(id, later, None);
    }
    assert!(s.due(later).is_empty());
}

#[test]
fn disabling_auto_keeps_only_approved_manual_recovery() {
    let at = Instant::now();
    let mut s = schedule(at);
    send(&mut s, at, "main", json!({"changed":"notes"}));
    s.reconcile(
        &BTreeMap::from([(
            NOTES,
            Source {
                scope: Scope::Notes,
                automatic: false,
            },
        )]),
        at,
    );
    assert!(send(&mut s, at, "main", json!({"changed":"notes"})).is_empty());
    assert_eq!(s.wait(at), Some(seconds(90)));
    s.approved(NOTES, at);
    assert_eq!(s.wait(at), Some(BATCH));
    assert!(s.begin(NOTES, at + BATCH, false));
    s.finish(NOTES, at + BATCH, None);
    assert_eq!(s.wait(at + BATCH), Some(seconds(90)));
}

#[test]
fn quiet_ten_minute_schedule_vs_five_second_baseline() {
    // [0,600) zero-cost simulated checks. No claim about HTTP latency or
    // requests per pass; those are counted in the QA build on real I/O.
    let at = Instant::now();
    let mut s = Scheduler::default();
    let mut passes = 0;
    s.reconcile(
        &BTreeMap::from([
            (
                NOTES,
                Source {
                    scope: Scope::Notes,
                    automatic: true,
                },
            ),
            (
                MFA,
                Source {
                    scope: Scope::Totp,
                    automatic: true,
                },
            ),
        ]),
        at,
    );
    let mut now = at;
    while now < at + seconds(600) {
        for id in s.due(now) {
            assert!(s.begin(id, now, false));
            s.finish(id, now, None);
            passes += 1;
        }
        let wait = s.wait(now).unwrap();
        assert!(wait > Duration::ZERO);
        now += wait;
    }
    assert_eq!(passes, 30);
    assert_eq!(2 * 600 / 5, 240);
}

#[test]
fn wake_contract_rejects_payloads_and_misrouted_or_stale_targets() {
    use crate::storage::{Request, providers::Routed};
    let legacy: Routed = serde_json::from_value(json!({"kind":"wake","changed":"notes"})).unwrap();
    assert!(
        matches!(legacy.request,Request::Wake(ref hint) if hint.detached("notes-1") && !hint.detached("plugin-mfa"))
    );
    for wire in [
        json!({"kind":"wake","reason":"other"}),
        json!({"kind":"wake","reason":"saved","changed":"notes","password":"invalid"}),
        json!({"kind":"wake","sourceId":"not-a-uuid"}),
        json!({"kind":"wake","reason":"activity","scope":"files","approval":true}),
    ] {
        assert!(serde_json::from_value::<Routed>(wire).is_err());
    }
    let at = Instant::now();
    let mut s = schedule(at);
    for wire in [
        json!({"reason":"saved","scope":"files","sourceId":NOTES}),
        json!({"reason":"saved","changed":"notes","scope":"totp"}),
        json!({"reason":"saved"}),
        json!({"reason":"module","sourceId":Uuid::nil()}),
    ] {
        assert!(
            s.hint(at, "main", serde_json::from_value(wire).unwrap(), |_| true)
                .is_err()
        );
    }
    assert!(s.due(at).is_empty());
}
