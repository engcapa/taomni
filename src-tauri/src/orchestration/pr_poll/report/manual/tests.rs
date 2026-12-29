use super::super::tests::{Fixture, fixture, main_actor, request, snapshot};
use super::*;
use crate::orchestration::{automation_rt::PrPollSnapshot, pr_poll::Baseline};

fn target() -> Target {
    Target {
        generation: "g".into(),
        run_id: "".into(),
        task_id: "".into(),
        repo_id: "org/repo".into(),
        pr_number: 9,
    }
}
pub(super) fn bound(f: &Fixture) -> Target {
    Target {
        run_id: f.target["runId"].as_str().unwrap().into(),
        task_id: f.target["taskId"].as_str().unwrap().into(),
        ..target()
    }
}

pub(super) fn public() -> Credential {
    Credential {
        token: None,
        proof: None,
    }
}
pub(super) fn plan(f: &Fixture) -> (Target, String, Arc<Route>) {
    let t = bound(f);
    let r = f
        .owner
        .pr_reports
        .1
        .review(false, &f.owner, t.clone(), f.owner.vault_epoch(), &public())
        .unwrap();
    assert_eq!(r["status"], "review");
    assert_eq!(r["target"], json!(t));
    assert_eq!(r["head"], f.watch.head);
    assert_eq!(r["authenticated"], false);
    (
        t,
        r["ticket"].as_str().unwrap().into(),
        Arc::new(Choice::Direct.resolve(&f.owner).unwrap()),
    )
}

pub(super) fn start<'a>(f: &'a Fixture, t: &Target, ticket: &str, route: &Route) -> Active<'a> {
    f.owner
        .pr_reports
        .1
        .begin(
            false,
            &f.owner,
            t,
            f.owner.vault_epoch(),
            ticket,
            &f.watch.head,
            route,
            &public(),
        )
        .unwrap()
}

pub(super) fn sample() -> PrPollSnapshot {
    PrPollSnapshot {
        head_oid: "a".repeat(40),
        check_event_head_oid: "a".repeat(40),
        checks_pending: true,
        checks_changed: true,
        conflict_changed: true,
        merge_queue_changed: true,
        review_cursor: Some("45".into()),
        new_comments: 9,
        merged_or_closed: None,
        rate_limit_retry_after_ms: None,
        read_error: None,
    }
}
fn data() -> Baseline {
    Baseline {
        snapshot: Some(snapshot(17)),
        checks: Some("f".repeat(64)),
        dirty: Some(true),
        queued: Some(false),
    }
}

pub(super) fn durable(f: &Fixture) -> Value {
    let s = f.owner.store_guard().unwrap();
    let row:String=s.conn.query_row(
        "SELECT json_array(w.updated_at_ms,w.last_checked_ms,w.comment_only_streak,w.consecutive_read_failures,
            w.review_cursor,w.head_oid,w.paused,w.terminated,p.due_ms,p.checks_hash,
            (SELECT COUNT(*) FROM runs),(SELECT COUNT(*) FROM pr_revision_queue))
         FROM pr_watches w LEFT JOIN pr_poll_state p ON w.pr_key=p.pr_key",[],|r|r.get(0)).unwrap();
    json!([s.watermark_seq().unwrap(), row])
}

#[test]
fn r436_no_proxy_or_cursor_change_before_confirmation_and_no_worker_supplied_network_parameters() {
    let f = fixture();
    let before = durable(&f);
    let (t, id, _) = plan(&f);
    assert!(matches!(
        policy::route(&f.owner.store_guard().unwrap()).unwrap(),
        Choice::Settings
    ));
    let good = json!({"mode":"manual","target":t,"operation":{"type":"fetch","ticket":id,"head":f.watch.head,
        "confirmed":true,"route":{"mode":"direct"}}});
    assert!(serde_json::from_value::<Request>(good.clone()).is_ok());
    for key in [
        "url",
        "base",
        "accessToken",
        "proxy",
        "cursor",
        "repoId",
        "authorization",
    ] {
        let mut forged = good.clone();
        forged["operation"][key] = json!("spoofed");
        assert!(serde_json::from_value::<Request>(forged).is_err());
    }
    assert!(
        f.owner
            .pr_reports
            .1
            .stop(&f.owner, &t, &id, f.owner.vault_epoch())
            .is_ok()
    );
    assert_eq!(before, durable(&f));
}

#[tokio::test]
async fn r436_manual_ingress_rejects_detached_peers_bad_protocol_unknown_fields_and_missing_confirmation()
 {
    let f = fixture();
    let t = bound(&f);
    let manual = |op: Value| request(json!({"mode":"manual","target":t,"operation":op}));
    let review = manual(json!({"type":"review"}));
    // A bare internally tagged unit variant otherwise ignores extra data.
    assert!(serde_json::from_value::<Request>(review.params.clone()).is_ok());
    assert!(
        serde_json::from_value::<Request>(manual(json!({"type":"review","extra":true})).params)
            .is_err()
    );
    for mode in ["settings", "direct"] {
        let injected = manual(
            json!({"type":"fetch","ticket":"x","head":"x","confirmed":true,
            "route":{"mode":mode,"url":"https://unexpected.invalid"}}),
        );
        assert!(serde_json::from_value::<Request>(injected.params).is_err());
    }
    let service = Arc::new(f.owner);
    let epoch = service.vault_epoch();
    let mut worker = main_actor();
    worker.role = crate::orchestration::contract::PrincipalRole::Worker;
    for actor in [
        worker,
        AuthenticatedPrincipal::desktop_human("other", now_ms()),
    ] {
        assert!(!service.manual_pr_request(&actor, &review, epoch).await.ok);
    }
    let mut bad = review.clone();
    bad.protocol = "other".into();
    for req in [
        bad,
        manual(json!({"type":"review","extra":"injection"})),
        manual(json!({
            "type":"fetch","ticket":"x","head":"x","confirmed":false,"route":{"mode":"direct"}
        })),
    ] {
        assert!(
            !service
                .manual_pr_request(&main_actor(), &req, epoch)
                .await
                .ok
        );
    }
    assert!(service.pr_reports.1.session.lock().unwrap().is_none());
}

#[test]
fn r436_same_commit_manual_review_never_wakes_the_automatic_queue_or_advances_a_cursor() {
    let f = fixture();
    f.publish(1);
    let original = f.read();
    let before = durable(&f);
    let (t, id, route) = plan(&f);
    let work = start(&f, &t, &id, &route);
    let report = work.finish(&f.owner, route, sample(), data()).unwrap();
    assert_eq!(report["status"], "manual");
    let first = &report["page"];
    assert_eq!(first["report"]["next"], 16);
    assert_eq!(first["report"]["ticket"], id);
    assert!(first["nextPollAtMs"].is_null());
    assert_eq!(
        first["report"]["expiresAtMs"].as_i64().unwrap()
            - first["report"]["observedAtMs"].as_i64().unwrap(),
        30_000
    );
    let next = f
        .owner
        .pr_reports
        .1
        .next(
            &f.owner,
            &t,
            f.owner.vault_epoch(),
            Cursor {
                ticket: id.clone(),
                offset: 16,
            },
            &public(),
        )
        .unwrap();
    assert_eq!(next["page"]["report"]["checks"][0]["id"], "17");
    assert!(next["page"]["report"]["next"].is_null());
    assert_eq!(original, f.read());
    assert_eq!(before, durable(&f));
    assert!(matches!(
        policy::route(&f.owner.store_guard().unwrap()).unwrap(),
        Choice::Direct
    ));
    assert!(
        f.owner
            .pr_reports
            .1
            .stop(&f.owner, &t, &id, f.owner.vault_epoch())
            .is_ok()
    );
    assert!(
        f.owner
            .pr_reports
            .1
            .next(
                &f.owner,
                &t,
                f.owner.vault_epoch(),
                Cursor {
                    ticket: id,
                    offset: 16
                },
                &public()
            )
            .is_err()
    );
}

#[test]
fn r436_review_binds_exact_target_head_route_revision_and_single_use_ticket() {
    let f = fixture();
    let (t, first, route) = plan(&f);
    let (_, second, _) = plan(&f);
    let engine = &f.owner.pr_reports.1;
    let epoch = f.owner.vault_epoch();
    let begin = |target: &Target, ticket: &str, head: &str| {
        engine
            .begin(
                false,
                &f.owner,
                target,
                epoch,
                ticket,
                head,
                &route,
                &public(),
            )
            .is_ok()
    };
    assert!(!begin(&t, &first, &f.watch.head));
    assert!(!begin(&target(), &second, &f.watch.head));
    assert!(!begin(&t, &second, &"b".repeat(40)));
    assert!(!engine.stop(&f.owner, &t, &first, epoch).is_ok());
    let work = start(&f, &t, &second, &route);
    assert!(!begin(&t, &second, &f.watch.head));
    assert!(
        engine
            .review(false, &f.owner, t.clone(), epoch, &public())
            .is_err()
    );
    drop(work);
    assert!(!begin(&t, &second, &f.watch.head));
    let (_, last, _) = plan(&f);
    f.sql("UPDATE settings SET value_json='{\"mode\":\"settings\"}' WHERE key='github.manual.route.v1'");
    assert!(!begin(&t, &last, &f.watch.head));
}

#[test]
fn r436_stop_is_exact_and_disarms_an_outstanding_transport_and_late_response() {
    let f = fixture();
    let (t, id, route) = plan(&f);
    let mut work = start(&f, &t, &id, &route);
    let engine = &f.owner.pr_reports.1;
    let epoch = f.owner.vault_epoch();
    assert!(engine.stop(&f.owner, &target(), &id, epoch).is_err());
    assert!(engine.stop(&f.owner, &t, &id, epoch + 1).is_err());
    assert!(matches!(
        work.stop.try_recv(),
        Err(oneshot::error::TryRecvError::Empty)
    ));
    engine.stop(&f.owner, &t, &id, epoch).unwrap();
    assert!(matches!(
        work.stop.try_recv(),
        Err(oneshot::error::TryRecvError::Closed)
    ));
    let (_, new_ticket, _) = plan(&f);
    assert!(work.finish(&f.owner, route, sample(), data()).is_err());
    drop(work);
    assert!(engine.stop(&f.owner, &t, &new_ticket, epoch).is_ok());
}

#[test]
fn r436_locked_revoked_paused_and_replaced_targets_cannot_release_or_page_results() {
    for sql in [
        "UPDATE pr_watches SET paused=1",
        "UPDATE pr_watches SET updated_at_ms=updated_at_ms+1",
        "UPDATE runs SET coordinator_principal='other'",
        "UPDATE pr_watches SET terminated=1",
        "UPDATE settings SET value_json='malformed' WHERE key='github.manual.route.v1'",
    ] {
        let f = fixture();
        let (t, id, route) = plan(&f);
        let work = start(&f, &t, &id, &route);
        f.sql(sql);
        assert!(work.finish(&f.owner, route, sample(), data()).is_err());
    }
    let f = fixture();
    let (t, id, route) = plan(&f);
    let mut work = start(&f, &t, &id, &route);
    f.owner.on_vault_locked(now_ms()).unwrap();
    f.owner.on_vault_unlocked();
    assert!(matches!(
        work.stop.try_recv(),
        Err(oneshot::error::TryRecvError::Closed)
    ));
    assert!(work.finish(&f.owner, route, sample(), data()).is_err());
    assert!(f.owner.pr_reports.1.session.lock().unwrap().is_none());
}

#[test]
fn r436_changed_and_closed_heads_withdraw_previous_reports_without_moving_the_watch() {
    for closed in [false, true] {
        let f = fixture();
        f.publish(2);
        assert_eq!(f.read()["status"], "observed");
        let (t, id, route) = plan(&f);
        let work = start(&f, &t, &id, &route);
        let mut event = sample();
        if closed {
            event.merged_or_closed = Some("closed".into());
        } else {
            event.head_oid = "b".repeat(40);
        }
        let failed = work
            .finish(&f.owner, route, event, Baseline::default())
            .unwrap_err();
        assert_eq!(failed.message_key, "orch.error.prHeadChanged");
        assert_eq!(f.read()["status"], "waiting");
        assert_eq!(f.read()["head"], f.watch.head);
        assert!(f.owner.pr_reports.0.lock().unwrap().is_empty());
        let s = f.owner.store_guard().unwrap();
        assert!(s.conn.query_row("SELECT review_cursor IS NULL AND terminated=0 AND updated_at_ms>?1 FROM pr_watches",[f.at],|r|r.get::<_,bool>(0)).unwrap());
        assert_eq!(
            s.conn
                .query_row("SELECT COUNT(*) FROM pr_revision_queue", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
}

#[test]
fn r436_rate_limits_cover_the_identity_and_new_watches_without_weakening_longer_deadlines() {
    let f = fixture();
    f.publish(1);
    let (t, id, route) = plan(&f);
    let work = start(&f, &t, &id, &route);
    let mut event = sample();
    event.rate_limit_retry_after_ms = Some(900_000);
    event.read_error = Some("github_rate_limited".into());
    assert_eq!(
        work.finish(&f.owner, route, event, Baseline::default())
            .unwrap_err()
            .message_key,
        "orch.error.prRateLimited"
    );
    drop(work);
    assert!(
        f.owner
            .pr_reports
            .1
            .review(false, &f.owner, t, f.owner.vault_epoch(), &public())
            .is_err()
    );
    let s = f.owner.store_guard().unwrap();
    let due = || {
        s.conn
            .query_row("SELECT due_ms FROM pr_poll_state", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap()
    };
    let at = due();
    assert!(at >= f.at + 900_000);
    record_backoff(&s, f.at + 35_000, f.at).unwrap();
    assert_eq!(due(), at);
    assert!(blocked(&s, at - 1).unwrap());
    assert!(!blocked(&s, at).unwrap());
}

#[test]
fn r436_malformed_backoff_expired_reviews_and_unusable_routes_are_never_direct_fallbacks() {
    let f = fixture();
    let (t, id, route) = plan(&f);
    f.owner
        .pr_reports
        .1
        .session
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .binding
        .until = Instant::now();
    assert!(
        f.owner
            .pr_reports
            .1
            .begin(
                false,
                &f.owner,
                &t,
                f.owner.vault_epoch(),
                &id,
                &f.watch.head,
                &route,
                &public()
            )
            .is_err()
    );
    for url in [
        "file:///tmp/proxy",
        "http://user:pass@host",
        "http://example.com/path",
    ] {
        assert!(
            Choice::Custom { url: url.into() }
                .resolve(&f.owner)
                .is_err()
        );
    }
    assert!(Choice::Settings.resolve(&f.owner).is_err());
    f.sql("INSERT INTO settings(key,value_json,updated_at) VALUES('github.watch.read.retry.v1','invalid',1)");
    assert!(blocked(&f.owner.store_guard().unwrap(), now_ms()).is_err());
    assert!(
        f.owner
            .pr_reports
            .1
            .review(false, &f.owner, t, f.owner.vault_epoch(), &public())
            .is_err()
    );
}

#[test]
fn r436_credentials_are_bound_privately_and_changed_evidence_invalidates_before_launch() {
    let f = fixture();
    let t = bound(&f);
    let epoch = f.owner.vault_epoch();
    let engine = &f.owner.pr_reports.1;
    let a = Credential::test_sample("vault:watch-a", "fixture-value").unwrap();
    let b = Credential::test_sample("vault:watch-b", "fixture-value").unwrap();
    let c = Credential::test_sample("vault:watch-a", "changed").unwrap();
    let review = engine
        .review(false, &f.owner, t.clone(), epoch, &a)
        .unwrap();
    assert_eq!(review["authenticated"], true);
    assert!(!review.to_string().contains("fixture-value"));
    assert!(!review.to_string().contains("vault:"));
    let route = Choice::Direct.resolve(&f.owner).unwrap();
    for wrong in [b, c, public()] {
        assert!(
            engine
                .begin(
                    false,
                    &f.owner,
                    &t,
                    epoch,
                    review["ticket"].as_str().unwrap(),
                    &f.watch.head,
                    &route,
                    &wrong
                )
                .is_err()
        );
    }
    for (reference, token) in [("raw", "missing"), ("vault:x", ""), ("vault:x", "a\nb")] {
        assert!(Credential::test_sample(reference, token).is_err());
    }
}

#[test]
fn r436_incomplete_or_mismatched_results_never_replace_the_automatic_observation() {
    let f = fixture();
    f.publish(2);
    let original = f.read();
    for (event, baseline) in [
        (sample(), Baseline::default()),
        (
            sample(),
            Baseline {
                checks: None,
                ..data()
            },
        ),
        (
            PrPollSnapshot {
                read_error: Some("failed".into()),
                ..sample()
            },
            data(),
        ),
        (
            PrPollSnapshot {
                check_event_head_oid: "b".repeat(40),
                ..sample()
            },
            data(),
        ),
    ] {
        let (t, id, route) = plan(&f);
        let work = start(&f, &t, &id, &route);
        assert!(work.finish(&f.owner, route, event, baseline).is_err());
        assert_eq!(f.read(), original);
    }
}

#[test]
fn r436_after_a_new_automatic_revision_the_manual_ticket_no_longer_pages() {
    let f = fixture();
    let (t, id, route) = plan(&f);
    let work = start(&f, &t, &id, &route);
    work.finish(&f.owner, route, sample(), data()).unwrap();
    f.sql("UPDATE pr_watches SET updated_at_ms=updated_at_ms+1");
    assert!(
        f.owner
            .pr_reports
            .1
            .next(
                &f.owner,
                &t,
                f.owner.vault_epoch(),
                Cursor {
                    ticket: id,
                    offset: 16
                },
                &public()
            )
            .is_err()
    );
    assert!(f.owner.pr_reports.1.session.lock().unwrap().is_none());
}

#[tokio::test]
#[ignore = "Hosted native loopback, cancellation and GitHub read lifecycle"]
async fn orchestration_native_manual_pr_refresh_reads_once_and_cancels_without_a_wake() {
    use axum::{Json, Router, routing::get};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let f = fixture();
    f.publish(1);
    let before = durable(&f);
    let slow = Arc::new(AtomicBool::new(false));
    let hits = Arc::new(AtomicUsize::new(0));
    let slow_copy = slow.clone();
    let hits_copy = hits.clone();
    let app = Router::new()
        .route(
            "/repos/org/repo/pulls/9",
            get(move |headers: axum::http::HeaderMap| {
                let slow = slow_copy.load(Ordering::SeqCst);
                assert!(!headers.contains_key("authorization"));
                hits_copy.fetch_add(1, Ordering::SeqCst);
                async move {
                    if slow {
                        tokio::time::sleep(Duration::from_secs(8)).await;
                    }
                    Json(json!({"state":"open","merged":false,"head":{"sha":"a".repeat(40)}}))
                }
            }),
        )
        .route(
            &format!("/repos/org/repo/commits/{}/check-runs", "a".repeat(40)),
            get(|| async {
                Json(json!({"total_count":1,"check_runs":[{"id":11,"name":"Test",
              "conclusion":"failure","status":"completed","head_sha":"a".repeat(40)}]}))
            }),
        )
        .route(
            "/repos/org/repo/pulls/9/reviews",
            get(|| async {
                Json(json!([{"id":45,"state":"APPROVED",
            "commit_id":"a".repeat(40),"body":"not projected"}]))
            }),
        )
        .route(
            "/repos/org/repo/issues/9/comments",
            get(|| async { Json(json!([{"id":4,"body":"not projected"}])) }),
        )
        .route(
            "/repos/org/repo/pulls/9/comments",
            get(|| async { Json(json!([])) }),
        );
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let (t, id, route) = plan(&f);
    let mut work = start(&f, &t, &id, &route);
    let report = work
        .read(&f.owner, route, public(), Some((&client, &base)))
        .await
        .unwrap();
    assert_eq!(report["page"]["report"]["totals"]["attention"], 1);
    assert_eq!(report["page"]["report"]["reviews"]["approved"], 1);
    assert_eq!(report["page"]["report"]["issueComments"], 1);
    assert!(!report.to_string().contains("not projected"));
    assert_eq!(durable(&f), before);
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    slow.store(true, Ordering::SeqCst);
    let (t, id, route) = plan(&f);
    let mut pending = start(&f, &t, &id, &route);
    let cancel = async {
        while hits.load(Ordering::SeqCst) < 3 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        f.owner
            .pr_reports
            .1
            .stop(&f.owner, &t, &id, f.owner.vault_epoch())
            .unwrap();
    };
    let read = pending.read(&f.owner, route, public(), Some((&client, &base)));
    tokio::time::timeout(Duration::from_secs(3), async {
        let (result, ()) = tokio::join!(read, cancel);
        assert!(result.is_err());
    })
    .await
    .unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 3);
    assert_eq!(durable(&f), before);
    assert_eq!(f.read()["report"]["totals"]["passed"], 1);
    slow.store(false, Ordering::SeqCst);
    let id = feedback_tests::approve(&f);
    let engine = &f.owner.pr_reports.1;
    let route = Arc::new(Choice::Direct.resolve(&f.owner).unwrap());
    let mut fresh = engine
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
    let report = fresh
        .read(&f.owner, route, public(), Some((&client, &base)))
        .await
        .unwrap();
    assert!(!report.to_string().contains("not projected"));
    assert_eq!(hits.load(Ordering::SeqCst), 5);
    for kind in [feedback::Kind::Reviews, feedback::Kind::Discussion] {
        let response = engine
            .details(&f.owner, &t, f.owner.vault_epoch(), &id, kind, 0, &public())
            .unwrap();
        assert_eq!(response["feedback"]["rows"][0]["text"], "not projected");
    }
    assert_eq!(hits.load(Ordering::SeqCst), 5);
    assert_eq!(durable(&f), before);
    server.abort();
    let _ = server.await;
}

mod feedback_tests;
