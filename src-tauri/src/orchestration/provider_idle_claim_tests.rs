//! The same execution can be claimed before a rotation, then resumed in
//! the idle interval. Its earlier reservation must never cover the resume.
use super::*;
use crate::orchestration::{billing_identity::Identity, store::OrchestrationStore};
use rusqlite::params;

fn pin(s: &OrchestrationStore, login: &Identity, epoch: i64, at: i64) {
    s.pin_login_witness(login, &"a".repeat(64), at).unwrap();
    s.conn.execute("INSERT INTO dispatch_billing_pins(dispatch_id,epoch,profile_generation,identity_json,verified_at_ms)
        VALUES('work',?1,?2,?3,?4)", params![epoch,s.generation(),serde_json::to_string(login).unwrap(),at]).unwrap();
}

fn initial(s: &OrchestrationStore, other: &Identity, at: i64) {
    s.conn.execute("INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,policy_version,state,created_at)
        VALUES('prior','independent','main','quiet','desktop-human','Claude Code','1','active',?1)",[at]).unwrap();
    s.conn.execute("INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,
        attempt_count,revision,created_at,updated_at)
        VALUES('actor','prior','read','Claude Code','main','{}','[]','completed',1,17,?1,?1)",[at]).unwrap();
    s.conn
        .execute(
            "INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,
        grant_set_id,epoch,state,slot_held,created_at,settled_at)
        VALUES('work','actor',1,'Claude Code','local','tree','grant',2,'settled',0,?1,?1+20)",
            [at],
        )
        .unwrap();
    // The initial revision follows the task. Its pin is always epoch one.
    s.append_event(Some("prior"),"work",13,"dispatch.claimed",
        &json!({"dispatchId":"work","taskId":"actor","attemptSeq":1,"slotHeld":true,"branch":"main"}),at).unwrap();
    pin(s, other, 1, at);
}

fn sample(
    before: bool,
    modify: impl FnOnce(&OrchestrationStore, &Identity, i64),
    inspect: impl FnOnce(&OrchestrationStore, &lineage::History, i64),
) {
    let (dir, _f, svc, at) = setup_series(2);
    let mut log = Vec::new();
    record(&mut log, &svc, dir.path(), now_ms());
    perform(&svc, book(&catalog(&svc), 2)).unwrap();
    let mut other = log[0].0.identity.clone();
    other.instance = "other-instance".into();
    other.proof_id = "other-proof".into();
    other.account = "other-account".into();
    if before {
        initial(&svc.store_guard().unwrap(), &other, at - 1);
    }
    claim_at(&svc, at + 1).unwrap();
    {
        let s = svc.store_guard().unwrap();
        if !before {
            initial(&s, &other, at + 5);
        }
        let when = at + 10;
        s.append_event(
            Some("prior"),
            "work",
            2,
            "dispatch.resumed",
            &json!({"dispatchId":"work","taskId":"actor","epoch":2}),
            when,
        )
        .unwrap();
        modify(&s, &other, when);
    }
    claim_at(&svc, at + PERIOD + 1).unwrap();
    let now = at + PERIOD + 100;
    record(&mut log, &svc, dir.path(), now - 30);
    let history = collect(&svc, dir.path(), &log, now).unwrap();
    inspect(&svc.store_guard().unwrap(), &history, now);
}

fn complete(s: &OrchestrationStore, other: &Identity, when: i64) {
    pin(s, other, 2, when);
}

#[test]
fn r1291_previous_epoch_never_accounts_for_a_resume_inside_an_idle_window() {
    sample(
        true,
        |_, _, _| {},
        |s, history, now| {
            assert!(history.review(s, now).is_err());
        },
    );
    sample(true, complete, |s, history, now| {
        let chain = history.review(s, now).unwrap();
        assert_eq!(chain.periods[0].other_claims, None);
        assert_eq!(chain.periods[1].other_claims, Some(1));
        assert_eq!(chain.periods[2].other_claims, None);
    });
}

#[test]
fn r1291_task_revision_and_resume_epoch_have_separate_claim_receipts() {
    sample(false, complete, |s, history, now| {
        let old = history.review(s, now).unwrap();
        assert_eq!(old.periods[1].other_claims, Some(2));
        assert_eq!(old.digest, history.review(s, now).unwrap().digest);
        s.conn
            .execute(
                "UPDATE events SET revision=revision+1 WHERE entity_id='work'
            AND event_type='dispatch.claimed'",
                [],
            )
            .unwrap();
        let revised = history.review(s, now).unwrap();
        assert_eq!(revised.periods[1].other_claims, Some(2));
        assert_ne!(old.digest, revised.digest);
    });
}

#[test]
fn r1291_each_external_claim_must_still_match_the_run_attempt_epoch_and_exact_time() {
    sample(false, complete, |s, history, now| {
        let ok = history.review(s, now).unwrap();
        for sql in [
            "DELETE FROM events WHERE entity_id='work' AND event_type='dispatch.resumed'",
            "DELETE FROM events WHERE entity_id='work' AND event_type='dispatch.claimed'",
            "UPDATE events SET revision=1 WHERE entity_id='work' AND event_type='dispatch.resumed'",
            "UPDATE events SET run_id='new' WHERE entity_id='work' AND event_type='dispatch.resumed'",
            "UPDATE events SET projection_json=json_set(projection_json,'$.epoch',1) WHERE entity_id='work' AND event_type='dispatch.resumed'",
            "UPDATE events SET projection_json=json_set(projection_json,'$.taskId','crossed') WHERE entity_id='work' AND event_type='dispatch.resumed'",
            "UPDATE events SET projection_json=json_set(projection_json,'$.attemptSeq',2) WHERE entity_id='work' AND event_type='dispatch.claimed'",
            "UPDATE events SET created_at=created_at+1 WHERE entity_id='work' AND event_type='dispatch.claimed'",
            "UPDATE events SET created_at=0 WHERE entity_id='work' AND event_type='dispatch.resumed'",
            "UPDATE dispatches SET epoch=1 WHERE id='work'",
            "UPDATE dispatches SET created_at=created_at-1 WHERE id='work'",
            "DELETE FROM dispatch_billing_pins WHERE dispatch_id='work' AND epoch=2",
            "DELETE FROM settings WHERE key GLOB 'provider.witness.v1.*' AND value_json='\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"'",
            "INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at)
               SELECT generation,run_id,entity_id,revision,event_type,projection_json,created_at FROM events
               WHERE entity_id='work' AND event_type='dispatch.resumed'",
        ] {
            s.conn.execute_batch("SAVEPOINT mismatch").unwrap();
            assert_eq!(s.conn.execute(sql,[]).unwrap(),1,"{sql}");
            assert!(history.review(s,now).is_err(),"{sql}");
            s.conn.execute_batch("ROLLBACK TO mismatch; RELEASE mismatch").unwrap();
        }
        assert_eq!(history.review(s, now).unwrap().digest, ok.digest);
    });
}

#[test]
fn r1291_same_count_with_wrong_epoch_or_rebound_account_cannot_explain_activity() {
    for fault in [
        "epoch",
        "account",
        "time",
        "issuer",
        "malformed",
        "authority",
    ] {
        sample(
            true,
            |s, other, at| {
                let mut next = other.clone();
                match fault {
                    "account" => next.account = "rebound".into(),
                    "issuer" => next.issuer = "unregistered".into(),
                    "authority" => next.key_id = "replaced".into(),
                    "malformed" => next.instance = "".into(),
                    _ => {}
                }
                pin(
                    s,
                    &next,
                    if fault == "epoch" { 3 } else { 2 },
                    at + i64::from(fault == "time"),
                );
            },
            |s, h, now| assert!(h.review(s, now).is_err(), "{fault}"),
        );
    }
}

#[test]
fn r1291_omitting_both_a_new_dispatch_event_and_its_pin_does_not_create_an_idle_period() {
    sample(false, complete, |s, h, now| {
        assert!(h.review(s, now).is_ok());
        s.conn
            .execute("DELETE FROM events WHERE entity_id='work'", [])
            .unwrap();
        s.conn
            .execute(
                "DELETE FROM dispatch_billing_pins WHERE dispatch_id='work'",
                [],
            )
            .unwrap();
        assert!(h.review(s, now).is_err());
    })
}
