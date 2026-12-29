use super::*;
use crate::orchestration::pr_poll::report::feedback::Kind;

pub(super) fn approve(f: &Fixture) -> String {
    let reply = f
        .owner
        .pr_reports
        .1
        .review(true, &f.owner, bound(f), f.owner.vault_epoch(), &public())
        .unwrap();
    assert_eq!(reply["status"], "reviewFeedback");
    assert_eq!(reply.as_object().unwrap().len(), 7);
    reply["ticket"].as_str().unwrap().to_owned()
}

fn observation() -> Baseline {
    let mut observed = data();
    let comments: Vec<_> = (1..=9)
        .map(|id| json!({"id":id,"body":format!("Public review {id}")}))
        .collect();
    let s = observed.snapshot.as_mut().unwrap();
    s.issue = comments.len();
    s.feedback = Some(Feedback::capture(&"a".repeat(40), None, &[], &comments, &[]).unwrap());
    observed
}

fn issue(f: &Fixture) -> String {
    let t = bound(f);
    let id = approve(f);
    let engine = &f.owner.pr_reports.1;
    let route = Arc::new(Choice::Direct.resolve(&f.owner).unwrap());
    let work = engine
        .begin(
            true,
            &f.owner,
            &t,
            f.owner.vault_epoch(),
            &id,
            &f.watch.head,
            &route,
            &public(),
        )
        .unwrap();
    let visible = work
        .finish(&f.owner, route, sample(), observation())
        .unwrap();
    assert!(!visible.to_string().contains("Public review"));
    id
}

fn read(f: &Fixture, ticket: &str, n: usize) -> Result<Value> {
    f.owner.pr_reports.1.details(
        &f.owner,
        &bound(f),
        f.owner.vault_epoch(),
        ticket,
        Kind::Discussion,
        n,
        &public(),
    )
}

#[test]
fn r446_feedback_needs_both_the_exact_inspection_and_a_matching_launch_decision() {
    let f = fixture();
    let engine = &f.owner.pr_reports.1;
    let epoch = f.owner.vault_epoch();
    let (t, id, route) = plan(&f);
    assert!(
        engine
            .begin(
                true,
                &f.owner,
                &t,
                epoch,
                &id,
                &f.watch.head,
                &route,
                &public()
            )
            .is_err()
    );
    let work = start(&f, &t, &id, &route);
    assert!(
        work.finish(&f.owner, route.clone(), sample(), observation())
            .is_err()
    );
    drop(work);
    let id = approve(&f);
    assert!(
        engine
            .begin(
                false,
                &f.owner,
                &t,
                epoch,
                &id,
                &f.watch.head,
                &route,
                &public()
            )
            .is_err()
    );
    let work = engine
        .begin(
            true,
            &f.owner,
            &t,
            epoch,
            &id,
            &f.watch.head,
            &route,
            &public(),
        )
        .unwrap();
    assert!(work.finish(&f.owner, route, sample(), data()).is_err());
    assert!(read(&f, &id, 0).is_err());
}

#[test]
fn r446_only_the_manual_feedback_ticket_pages_and_never_changes_poll_cursors_or_receipts() {
    let f = fixture();
    f.publish(1);
    let automatic = f.read();
    let before = durable(&f);
    let id = issue(&f);
    let first = read(&f, &id, 0).unwrap();
    assert_eq!(first["head"], f.watch.head);
    assert_eq!(first["ticket"], id);
    assert_eq!(first["target"], json!(bound(&f)));
    assert_eq!(first["feedback"]["category"], "discussion");
    assert_eq!(first["feedback"]["next"], 8);
    assert_eq!(first["feedback"]["rows"][0]["text"], "Public review 9");
    assert!(read(&f, automatic["report"]["ticket"].as_str().unwrap(), 0).is_err());
    assert_eq!(
        read(&f, &id, 8).unwrap()["feedback"]["rows"][0]["text"],
        "Public review 1"
    );
    assert_eq!(durable(&f), before);
    assert_eq!(automatic, f.read());
    let s = f.owner.store_guard().unwrap();
    let count: i64 = s
        .conn
        .query_row(
            "SELECT
        (SELECT COUNT(*) FROM settings WHERE value_json LIKE '%Public review%')+
        (SELECT COUNT(*) FROM events WHERE projection_json LIKE '%Public review%')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn r446_late_retirement_only_clears_the_same_observation_and_invalid_pages_fail_closed() {
    let f = fixture();
    let first = issue(&f);
    let second = issue(&f);
    let engine = &f.owner.pr_reports.1;
    engine.retire(&first);
    assert!(read(&f, &first, 0).is_err());
    assert!(read(&f, &second, 0).is_ok());
    engine.retire(&second);
    assert!(engine.session.lock().unwrap().is_none());
    assert!(read(&f, &second, 8).is_err());
    let third = issue(&f);
    assert!(read(&f, &third, 7).is_err());
    assert!(read(&f, &third, 8).is_err());
}

#[test]
fn r446_invalidation_on_route_vault_credential_or_revision_change_discards_private_text() {
    let f = fixture();
    let id = issue(&f);
    f.sql("UPDATE pr_watches SET updated_at_ms=updated_at_ms+1");
    assert!(read(&f, &id, 0).is_err());
    let id = issue(&f);
    let changed = Credential::test_sample("vault:another", "a-b-c").unwrap();
    let engine = &f.owner.pr_reports.1;
    assert!(
        engine
            .details(
                &f.owner,
                &bound(&f),
                f.owner.vault_epoch(),
                &id,
                Kind::Discussion,
                0,
                &changed
            )
            .is_err()
    );
    assert!(engine.session.lock().unwrap().is_none());
    let id = issue(&f);
    f.sql("UPDATE settings SET value_json='{\"mode\":\"settings\"}' WHERE key='github.manual.route.v1'");
    assert!(read(&f, &id, 8).is_err());
    let id = issue(&f);
    f.owner.on_vault_locked(now_ms()).unwrap();
    f.owner.on_vault_unlocked();
    assert!(read(&f, &id, 0).is_err());
    assert!(engine.session.lock().unwrap().is_none());
}

#[test]
fn r446_reject_stale_target_unknown_category_and_expired_read_even_before_cleanup() {
    let f = fixture();
    let id = issue(&f);
    let engine = &f.owner.pr_reports.1;
    for kind in ["reviews", "discussion", "inline"] {
        let q = json!({"mode":"manual","target":bound(&f),"operation":{"type":"feedback","ticket":id,"category":kind,"offset":0}});
        assert!(serde_json::from_value::<Request>(q.clone()).is_ok());
        for (key, invalid) in [
            ("category", json!("body")),
            ("offset", json!(-1)),
            ("url", json!("https://example.invalid")),
        ] {
            let mut forged = q.clone();
            forged["operation"][key] = invalid;
            assert!(serde_json::from_value::<Request>(forged).is_err());
        }
    }
    assert!(
        engine
            .details(
                &f.owner,
                &target(),
                f.owner.vault_epoch(),
                &id,
                Kind::Discussion,
                0,
                &public()
            )
            .is_err()
    );
    assert!(read(&f, &id, 0).is_ok());
    {
        let mut slot = engine.session.lock().unwrap();
        let Stage::Available(view) = &mut slot.as_mut().unwrap().stage else {
            panic!()
        };
        view.expires = now_ms();
    }
    assert!(read(&f, &id, 0).is_err());
    assert!(engine.session.lock().unwrap().is_none());
}
