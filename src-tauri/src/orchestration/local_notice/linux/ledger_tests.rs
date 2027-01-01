use super::*;

fn read(c: &Client) -> Value {
    c.inspect(|_, s| Ok(s.view())).unwrap()
}

fn rows(c: &Client) -> i64 {
    let store = c.service.store_guard().unwrap();
    store
        .conn
        .query_row(
            "SELECT count(*) FROM audit_log WHERE policy='notice.task.status.v1'",
            [],
            |r| r.get(0),
        )
        .unwrap()
}

#[test]
fn r1296_attempt_and_completion_are_one_way_and_never_prove_screen_delivery() {
    for (state, wire) in [
        (Outcome::Accepted, "accepted"),
        (Outcome::NotAccepted, "notAccepted"),
        (Outcome::Uncertain, "uncertain"),
    ] {
        let (_dir, c) = fixture(StatusKind::Completed);
        assert_eq!(read(&c), json!({"status":"available"}));
        let t = ticket(&c);
        assert_eq!(rows(&c), 0);
        let attempt = c.reserve(&t).unwrap();
        assert_eq!(rows(&c), 1);
        assert_eq!(read(&c)["status"], "uncertain");
        assert!(c.reserve(&t).is_err());
        assert!(c.enqueue(&t, &attempt, || true).unwrap());
        assert!(c.enqueue(&t, &attempt, || panic!("duplicate")).is_err());
        let done = c.conclude(&t, &attempt, state).unwrap();
        assert_eq!(done["result"], read(&c));
        assert_eq!(done["result"]["status"], wire);
        assert_eq!(done["result"]["deliveryConfirmed"], false);
        assert!(done["result"].get("sent").is_none());
        assert_eq!(rows(&c), 2);
        assert!(c.conclude(&t, &attempt, Outcome::Accepted).is_err());
        assert!(
            c.stage(source(&c), Language::Chinese, transport::fixture())
                .is_err()
        );
        assert_eq!(read(&c)["status"], wire);
    }
}

#[test]
fn r1296_local_audit_has_no_title_task_ids_approval_material_or_daemon_payload() {
    let (_dir, c) = fixture(StatusKind::Failed);
    let token = review(&c, Language::Chinese);
    let t = c.claim(&token, Language::Chinese).unwrap();
    let attempt = c.reserve(&t).unwrap();
    c.conclude(&t, &attempt, Outcome::NotAccepted).unwrap();
    let store = c.service.store_guard().unwrap();
    let mut query = store
        .conn
        .prepare("SELECT operation_id,result FROM audit_log WHERE policy='notice.task.status.v1'")
        .unwrap();
    for row in query
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .unwrap()
    {
        let (operation, raw) = row.unwrap();
        assert_eq!(operation, t.source.operation);
        assert_eq!(raw, serde_json::to_string(&attempt).unwrap());
        for secret in [
            "private-",
            &token,
            &c.original.binding.context,
            &c.original.binding.subscription_id,
            &c.original.binding.target.run_id,
            &c.original.binding.target.task_id,
            "disp-",
            "/run/user/",
            "org.freedesktop",
            "Taomni",
            "一项任务失败。",
            ":1.10",
        ] {
            assert!(!raw.contains(secret));
        }
    }
}

#[test]
fn r1296_relaunch_after_missing_final_commit_never_reopens_the_task_attempt() {
    let (dir, c) = fixture(StatusKind::Completed);
    let original = c.original.binding.target.clone();
    let first = ticket(&c);
    let attempt = c.reserve(&first).unwrap();
    assert!(c.enqueue(&first, &attempt, || true).unwrap());
    drop(c);
    let next = client(reopen(&dir), original);
    assert_eq!(read(&next)["status"], "uncertain");
    assert_eq!(rows(&next), 1);
    assert!(next.claim(&first.token, Language::English).is_err());
    assert!(
        next.stage(source(&next), Language::English, transport::fixture())
            .is_err()
    );
    assert!(next.reserve(&first).is_err());
}

#[test]
fn r1296_relaunch_after_acceptance_reads_the_record_and_never_repeats() {
    let (dir, c) = fixture(StatusKind::Failed);
    let original = c.original.binding.target.clone();
    let first = ticket(&c);
    let attempt = c.reserve(&first).unwrap();
    assert!(c.enqueue(&first, &attempt, || true).unwrap());
    let result = c.conclude(&first, &attempt, Outcome::Accepted).unwrap();
    drop(c);
    let next = client(reopen(&dir), original);
    assert_eq!(read(&next), result["result"]);
    assert_eq!(rows(&next), 2);
    assert!(
        next.stage(source(&next), Language::English, transport::fixture())
            .is_err()
    );
}

#[test]
fn r1296_relaunch_discards_preview_without_issuing_an_attempt() {
    let (dir, c) = fixture(StatusKind::Completed);
    let target = c.original.binding.target.clone();
    let token = review(&c, Language::English);
    drop(c);
    let next = client(reopen(&dir), target);
    assert!(next.claim(&token, Language::English).is_err());
    assert_eq!(read(&next)["status"], "available");
    assert_ne!(review(&next, Language::English), token);
    assert_eq!(rows(&next), 0);
}

#[test]
fn r1296_durable_rate_limit_counts_all_decisions_and_both_languages_after_restart() {
    let (dir, c) = fixture(StatusKind::Failed);
    let mut active = c;
    let mut first = 0;
    for (i, outcome) in [Outcome::Accepted, Outcome::Uncertain, Outcome::NotAccepted]
        .into_iter()
        .enumerate()
    {
        let language = if i == 1 {
            Language::Chinese
        } else {
            Language::English
        };
        let token = review(&active, language);
        let t = active.claim(&token, language).unwrap();
        let a = active.reserve(&t).unwrap();
        active.conclude(&t, &a, outcome).unwrap();
        let at = read(&active)["attemptedAtMs"].as_i64().unwrap();
        if i == 0 {
            first = at;
        }
        let next = settle(&active.service, StatusKind::Completed);
        active = client(active.service.clone(), next);
    }
    let fourth = active.original.binding.target.clone();
    drop(active);
    let c = client(reopen(&dir), fourth);
    let s = source(&c);
    assert_eq!(
        read(&c),
        json!({"status":"rateLimited","retryAtMs":first+60001})
    );
    assert!(
        c.stage(s.clone(), Language::Chinese, transport::fixture())
            .is_err()
    );
    let store = c.service.store_guard().unwrap();
    assert_eq!(
        receipt::status(&store, &s, first + 60_000).unwrap(),
        Status::Limited(first + 60_001)
    );
    assert_eq!(
        receipt::status(&store, &s, first + 60_001).unwrap(),
        Status::Available
    );
    assert!(receipt::status(&store, &s, first - 1).is_err());
}

#[test]
fn r1296_reservation_cannot_survive_failed_commit_or_run_outside_a_transaction() {
    let (_dir, c) = fixture(StatusKind::Completed);
    let t = ticket(&c);
    {
        let store = c.service.store_guard().unwrap();
        assert!(receipt::reserve(&store, &t.source, Language::Chinese, now_ms()).is_err());
    }
    sql(
        &c,
        "CREATE TEMP TRIGGER reject_attempt BEFORE INSERT ON audit_log
         WHEN NEW.policy='notice.task.status.v1'
         BEGIN SELECT RAISE(ABORT,'synthetic'); END;",
    );
    assert!(c.reserve(&t).is_err());
    assert_eq!(rows(&c), 0);
    assert_eq!(read(&c)["status"], "available");
}

#[test]
fn r1296_final_write_failure_cannot_turn_an_accepted_enqueue_into_a_retry() {
    let (_dir, c) = fixture(StatusKind::Completed);
    let t = ticket(&c);
    let a = c.reserve(&t).unwrap();
    assert!(c.enqueue(&t, &a, || true).unwrap());
    sql(
        &c,
        "CREATE TEMP TRIGGER reject_finish BEFORE INSERT ON audit_log
         WHEN NEW.policy='notice.task.status.v1'
         BEGIN SELECT RAISE(ABORT,'synthetic'); END;",
    );
    assert!(c.conclude(&t, &a, Outcome::Accepted).is_err());
    assert_eq!(read(&c)["status"], "uncertain");
    assert!(
        c.stage(source(&c), Language::English, transport::fixture())
            .is_err()
    );
    assert_eq!(rows(&c), 1);
}

#[test]
fn r1296_source_digest_and_run_state_must_survive_each_confirmation_boundary() {
    let (_dir, c) = fixture(StatusKind::Completed);
    let before = source(&c);
    sql(&c, "UPDATE runs SET state='settled'");
    assert!(
        c.stage(before, Language::English, transport::fixture())
            .is_err()
    );
    let t = ticket(&c);
    sql(&c, "UPDATE runs SET project_id='different'");
    assert!(c.reserve(&t).is_err());
    assert_eq!(rows(&c), 0);
    assert!(source(&c) != t.source);
}

#[test]
fn r1296_replaced_settlement_cannot_rebind_prior_receipt_or_reach_submission() {
    let (_dir, c) = fixture(StatusKind::Failed);
    let t = ticket(&c);
    let a = c.reserve(&t).unwrap();
    sql(&c, "UPDATE runs SET project_id='different'");
    assert!(c.enqueue(&t, &a, || panic!("target replaced")).is_err());
    assert!(c.inspect(|_, _| Ok(())).is_err());
    let new_source = proof::load(
        &c.service.store_guard().unwrap(),
        &c.original.binding.target,
    )
    .unwrap();
    assert_eq!(new_source.operation, t.source.operation);
    assert_ne!(new_source.binding, t.source.binding);
}

#[test]
fn r1296_renderer_replacement_and_cancellation_before_submission_reject_effects() {
    let (_dir, c) = fixture(StatusKind::Failed);
    let t = ticket(&c);
    let a = c.reserve(&t).unwrap();
    let Window::Fixture(generation) = &c.window else {
        unreachable!()
    };
    generation.store(8, Ordering::Release);
    assert!(c.enqueue(&t, &a, || panic!("old renderer")).is_err());
    let same = same_window(&c);
    same.service
        .desktop_actions
        .notifications
        .cancel(&same.original, &t.token)
        .unwrap();
    assert!(same.enqueue(&t, &a, || panic!("cancelled")).is_err());
    assert_eq!(read(&same)["status"], "uncertain");
}

#[test]
fn r1296_lock_before_publication_fences_the_original_attempt_and_response() {
    let (_dir, c) = fixture(StatusKind::Completed);
    let t = ticket(&c);
    let a = c.reserve(&t).unwrap();
    c.service.on_vault_locked(now_ms()).unwrap();
    c.service.on_vault_unlocked();
    assert!(c.enqueue(&t, &a, || panic!("old epoch")).is_err());
    assert!(c.conclude(&t, &a, Outcome::Accepted).is_err());
    let current = client(c.service.clone(), c.original.binding.target.clone());
    assert_eq!(read(&current)["status"], "uncertain");
    assert!(
        current
            .stage(source(&current), Language::English, transport::fixture())
            .is_err()
    );
}

#[test]
fn r1296_lost_subscription_after_io_cannot_receive_an_old_publication() {
    let (_dir, c) = fixture(StatusKind::Completed);
    let t = ticket(&c);
    let a = c.reserve(&t).unwrap();
    assert!(c.enqueue(&t, &a, || true).unwrap());
    assert!(c.service.unsubscribe(&c.original.binding.subscription_id));
    assert!(c.conclude(&t, &a, Outcome::Accepted).is_err());
    let current = client(c.service.clone(), c.original.binding.target.clone());
    assert_eq!(read(&current)["status"], "accepted");
    assert_eq!(rows(&current), 2);
}

#[test]
fn r1296_malformed_trailing_rows_or_cross_actor_evidence_are_never_claimed() {
    let (_dir, c) = fixture(StatusKind::Completed);
    let t = ticket(&c);
    let a = c.reserve(&t).unwrap();
    c.conclude(&t, &a, Outcome::NotAccepted).unwrap();
    let store = c.service.store_guard().unwrap();
    for mutation in [
        "UPDATE audit_log SET actor='worker' WHERE policy='notice.task.status.v1'",
        "UPDATE audit_log SET result='{}' WHERE policy='notice.task.status.v1'",
        "UPDATE audit_log SET decision='delivered' WHERE decision='notAccepted'",
        "UPDATE audit_log SET created_at=1 WHERE decision='notAccepted'",
        "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
         SELECT operation_id,actor,policy,decision,result,created_at FROM audit_log
         WHERE policy='notice.task.status.v1' AND decision='attempt'",
    ] {
        store.conn.execute_batch("SAVEPOINT forged").unwrap();
        if let Ok(n) = store.conn.execute(mutation, []) {
            assert!(n > 0);
            assert!(receipt::status(&store, &t.source, now_ms()).is_err());
        }
        store
            .conn
            .execute_batch("ROLLBACK TO forged; RELEASE forged")
            .unwrap();
        assert!(receipt::status(&store, &t.source, now_ms()).is_ok());
    }
}

#[test]
fn r1296_busy_writer_never_waits_for_original_approval_or_retries_background_io() {
    let (_dir, c) = fixture(StatusKind::Completed);
    let t = ticket(&c);
    let a = c.reserve(&t).unwrap();
    let guard = c.service.store_guard().unwrap();
    assert!(c.enqueue(&t, &a, || panic!("busy store")).is_err());
    drop(guard);
    let result = c.conclude(&t, &a, Outcome::NotAccepted).unwrap();
    assert_eq!(result["result"]["status"], "notAccepted");
    assert!(c.enqueue(&t, &a, || panic!("retry")).is_err());
}
