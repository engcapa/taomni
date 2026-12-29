use super::*;
use crate::orchestration::contract::{
    CreateRunParams, ORCHESTRATION_PROTOCOL_V1, OrchestrationResponse,
};
use tempfile::TempDir;

const KEY: &str = "org/repo#9";

pub(super) struct Fixture {
    pub(super) owner: OrchestrationService,
    _dir: TempDir,
    pub(super) watch: Watch,
    pub(super) target: Value,
    pub(super) at: i64,
}

fn check(n: u64) -> Value {
    json!({"id":n,"head_sha":"a".repeat(40),"name":format!("Build {n}"),"status":"completed","conclusion":"success"})
}

pub(super) fn snapshot(n: u64) -> Summary {
    let rows = (1..=n).rev().map(check).collect::<Vec<_>>();
    Summary::project(&"a".repeat(40), "f".repeat(64), &rows, &[], 0, 0, None).unwrap()
}

pub(super) fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let owner = OrchestrationService::open_persistent(dir.path(), "g").unwrap();
    let at = now_ms();
    let head = "a".repeat(40);
    let (run, task) = owner
        .commit(|s| {
            let (run, task, _) = s.create_scoped_plan(
                "desktop-human",
                &CreateRunParams {
                    project_id: "example".into(),
                    base_ref: "main".into(),
                    objective: "review".into(),
                    lead_agent: "Codex".into(),
                    policy_ref: None,
                },
                &[],
                at - 3,
            )?;
            s.conn
                .execute(
                    "UPDATE runs SET state='active',pinned_repo_root='sample' WHERE id=?1",
                    [&run],
                )
                .unwrap();
            s.open_pr_watch(
                KEY,
                &run,
                &task,
                "github.com",
                "org/repo",
                9,
                &head,
                "main",
                at - 2,
            )?;
            Ok((run, task))
        })
        .unwrap();
    let watch = Watch {
        key: KEY.into(),
        repo: "org/repo".into(),
        number: 9,
        head,
        cursor: None,
        revision: at - 2,
        baseline: Default::default(),
    };
    let target = json!({"mode":"checks","generation":"g","runId":run,"taskId":task,"repoId":"org/repo","prNumber":9});
    Fixture {
        owner,
        _dir: dir,
        watch,
        target,
        at,
    }
}

pub(super) fn main_actor() -> AuthenticatedPrincipal {
    AuthenticatedPrincipal::desktop_human("main", now_ms())
}

pub(super) fn request(params: Value) -> OrchestrationRequest {
    // Deliberately repeat the same request ID across pages and revocation.
    OrchestrationRequest {
        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
        request_id: "a".repeat(64),
        command: "pr.watch".into(),
        params,
    }
}

impl Fixture {
    pub(super) fn publish(&self, n: u64) {
        self.owner.commit_then(|s|{
            s.conn.execute("UPDATE pr_watches SET updated_at_ms=?1,last_checked_ms=?1 WHERE pr_key=?2",params![self.at,KEY]).unwrap();
            s.conn.execute("INSERT INTO pr_poll_state(pr_key,due_ms,checks_hash) VALUES(?1,?2,?3)",
              params![KEY,self.at+120_000,"f".repeat(64)]).unwrap();
            Ok(())
        },|()|{
            self.owner.pr_reports.publish(&self.owner,&self.watch,Some(self.at),Some(snapshot(n)),self.owner.vault_epoch(),self.at);
            Ok(())
        }).unwrap()
    }

    fn run(&self, target: Value) -> OrchestrationResponse {
        self.owner.execute(&main_actor(), request(target))
    }

    pub(super) fn read(&self) -> Value {
        let response = self.run(self.target.clone());
        assert!(response.ok, "{response:?}");
        assert!(response.next.is_none());
        response.result.unwrap()
    }

    pub(super) fn sql(&self, stmt: &str) {
        self.owner
            .commit(|s| {
                s.conn.execute_batch(stmt).unwrap();
                Ok(())
            })
            .unwrap();
    }
}

#[test]
fn r426_only_complete_check_pages_can_produce_a_new_report() {
    let rows = (1..=100).map(check).collect::<Vec<_>>();
    let first = json!({"total_count":101,"check_runs":rows});
    let mut pages = Pages::default();
    assert!(!pages.accept(&first).unwrap());
    assert!(
        pages
            .accept(&json!({"total_count":101,"check_runs":[check(101)]}))
            .unwrap()
    );
    for tail in [
        json!({"total_count":101,"check_runs":[check(100)]}),
        json!({"total_count":100,"check_runs":[]}),
        json!({"total_count":101,"check_runs":[]}),
        json!({"total_count":101,"check_runs":[check(101),check(102)]}),
        json!({"total_count":101,"check_runs":[check(0)]}),
    ] {
        let mut pages = Pages::default();
        assert!(!pages.accept(&first).unwrap());
        assert!(pages.accept(&tail).is_err());
    }
    assert!(
        Pages::default()
            .accept(&json!({"total_count":100,"check_runs":rows}))
            .unwrap()
    );
    assert!(
        Pages::default()
            .accept(&json!({"total_count":0,"check_runs":[]}))
            .unwrap()
    );
    assert!(
        Pages::default()
            .accept(&json!({"total_count":1001,"check_runs":rows}))
            .is_err()
    );
    assert!(Pages::default().accept(&json!({"check_runs":[]})).is_err());
}

#[test]
fn r426_previous_checks_and_reviews_cannot_be_confused_with_current_results() {
    let f = fixture();
    let head = &f.watch.head;
    let mut old = check(2);
    old["head_sha"] = json!("b".repeat(40));
    let feedback = json!([
        {"id":1,"state":"APPROVED","commit_id":head,"body":"untrusted","user":{"login":"private"}},
        {"id":2,"state":"CHANGES_REQUESTED","commit_id":"b".repeat(40)},
        {"id":3,"state":"APPROVED"},
        {"id":4,"state":"DISMISSED","commit_id":head},
        {"id":5,"state":"PENDING","commit_id":head}
    ]);
    let s = Summary::project(
        head,
        "hash".into(),
        &[old, check(10), check(9)],
        feedback.as_array().unwrap(),
        2,
        1,
        None,
    )
    .unwrap();
    assert_eq!(
        json!(s.checks),
        json!([{"id":"9","state":"success","name":"Build 9"},{"id":"10","state":"success","name":"Build 10"}])
    );
    assert_eq!(s.excluded, 1);
    assert_eq!(
        json!(s.reviews),
        json!({"approved":1,"changesRequested":0,"commented":0,"dismissed":1,"other":1,"previous":1,"unlinked":1})
    );
    assert_eq!(
        json!(s.totals),
        json!({"passed":2,"attention":0,"pending":0,"other":0})
    );
    assert_eq!((s.issue, s.inline), (2, 1));
}

#[test]
fn r426_report_never_projects_remote_text_paths_credentials_or_unexpected_states() {
    let mut rows = Vec::new();
    let values = [
        ("completed", Some("neutral"), "https://example.com"),
        ("completed", Some("skipped"), "review\ntext"),
        ("completed", Some("cancelled"), "github_pat_untrusted"),
        ("in_progress", None, "Build privatekey"),
        ("queued", None, "<img>"),
        ("completed", Some("action_required"), "Bearer secret"),
        ("completed", Some("failure"), "test/dir"),
        ("completed", Some("timed_out"), "abc@corp.com"),
        ("completed", Some("startup_failure"), "ghp_unknown"),
        (
            "completed",
            Some("stale"),
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        ),
        ("deleted", Some("success"), "测试"),
    ];
    for (i, (status, end, label)) in values.iter().enumerate() {
        let mut row = check(i as u64 + 1);
        row["status"] = json!(status);
        row["conclusion"] = json!(end);
        row["name"] = json!(label);
        row["output"] = json!({"text":"private detail"});
        rows.push(row);
    }
    let s = Summary::project(
        &"a".repeat(40),
        "hash".into(),
        &rows,
        &[],
        0,
        0,
        Some("privatekey"),
    )
    .unwrap();
    assert_eq!(
        json!(s.totals),
        json!({"passed":0,"attention":6,"pending":2,"other":3})
    );
    let view = json!(s.checks);
    let keys = view.as_array().unwrap();
    for row in keys {
        assert_eq!(row.as_object().unwrap().len(), 3);
        assert!(row["name"].is_null());
    }
    let expected = [
        "neutral",
        "skipped",
        "cancelled",
        "running",
        "waiting",
        "actionRequired",
        "failure",
        "timedOut",
        "startupFailure",
        "stale",
        "unknown",
    ];
    assert_eq!(
        keys.iter()
            .map(|v| v["state"].as_str().unwrap())
            .collect::<Vec<_>>(),
        expected
    );
}

#[test]
fn r426_projection_rejects_incomplete_duplicate_or_excess_sources() {
    let head = "a".repeat(40);
    let accept = |rows: &[Value], reviews: &[Value], count| {
        Summary::project(&head, "x".into(), rows, reviews, count, 0, None).is_ok()
    };
    assert!(!accept(&[check(1), check(1)], &[], 0));
    assert!(!accept(&[json!({"id":1})], &[], 0));
    assert!(!accept(&[json!({"id":false,"head_sha":head})], &[], 0));
    assert!(!accept(&[], &[json!({"id":1}), json!({"id":1})], 0));
    assert!(!accept(&[], &[json!({})], 0));
    assert!(!accept(&[], &[], 1001));
    assert!(accept(&[check(u64::MAX)], &[], 1000));
}

#[test]
fn r426_watch_read_is_owner_only_never_creates_work_or_replays_a_cached_request() {
    let f = fixture();
    assert_eq!(f.read()["status"], "waiting");
    f.publish(17);
    let durable = || {
        f.owner.with_store(|s|{
        let state:(i64,i64,i64,i64,Option<String>)=s.conn.query_row(
            "SELECT (SELECT COUNT(*) FROM runs),(SELECT COUNT(*) FROM pr_revision_queue),updated_at_ms,
               (SELECT due_ms FROM pr_poll_state WHERE pr_key=?1),review_cursor FROM pr_watches WHERE pr_key=?1",
            [KEY],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).unwrap();
        Ok((s.watermark_seq()?,state))
    }).unwrap()
    };
    let before = durable();
    let page = f.read();
    let first = &page["report"];
    assert_eq!(page["status"], "observed");
    assert_eq!(first["checks"].as_array().unwrap().len(), 16);
    assert_eq!(first["next"], 16);
    let mut target = f.target.clone();
    target["cursor"] = json!({"ticket":first["ticket"],"offset":16});
    let next = f.run(target.clone()).result.unwrap();
    assert_eq!(
        next["report"]["checks"],
        json!([{"id":"17","state":"success","name":"Build 17"}])
    );
    assert!(next["report"]["next"].is_null());
    for offset in [0, 1, 15, 17, 32] {
        target["cursor"]["offset"] = json!(offset);
        assert!(!f.run(target.clone()).ok);
    }
    target["cursor"] = json!({"ticket":"reused","offset":16});
    assert!(!f.run(target).ok);
    assert_eq!(before, durable());
}

#[test]
fn r426_query_rechecks_desktop_generation_task_host_and_run_owner_on_every_page() {
    let f = fixture();
    f.publish(1);
    for key in [
        "generation",
        "runId",
        "taskId",
        "repoId",
        "prNumber",
        "unknown",
    ] {
        let mut bogus = f.target.clone();
        bogus[key] = json!("other");
        assert!(!f.run(bogus).ok);
    }
    let mut other = main_actor();
    other.subject = "someone".into();
    let mut bound = main_actor();
    bound.dispatch_id = Some("worker".into());
    let mut peer = main_actor();
    peer.audience = "other".into();
    for actor in [
        other,
        bound,
        peer,
        AuthenticatedPrincipal::desktop_human("detached", now_ms()),
    ] {
        let r = f.owner.execute(&actor, request(f.target.clone()));
        assert!(!r.ok && r.result.is_none());
    }
    for stmt in [
        "UPDATE pr_watches SET host='example.test'",
        "UPDATE pr_watches SET host='github.com'; UPDATE runs SET coordinator_principal='other'",
        "UPDATE runs SET coordinator_principal='desktop-human',pinned_repo_root=NULL",
    ] {
        f.sql(stmt);
        assert!(!f.run(f.target.clone()).ok);
    }
}

#[test]
fn r426_status_and_deadline_changes_withdraw_results_and_page_tickets() {
    let f = fixture();
    f.publish(17);
    let mut target = f.target.clone();
    target["cursor"] = json!({"offset":16,"ticket":f.read()["report"]["ticket"]});
    for (stmt, status) in [
        ("UPDATE pr_watches SET paused=1", "paused"),
        ("UPDATE pr_watches SET terminated=1", "terminated"),
        (
            "UPDATE pr_watches SET paused=0,terminated=0,consecutive_read_failures=1",
            "failed",
        ),
        (
            "UPDATE pr_watches SET consecutive_read_failures=0,updated_at_ms=updated_at_ms+1",
            "waiting",
        ),
        (
            "UPDATE pr_watches SET updated_at_ms=updated_at_ms-1; UPDATE pr_poll_state SET checks_hash=NULL",
            "waiting",
        ),
        ("UPDATE pr_poll_state SET due_ms=1", "waiting"),
    ] {
        f.sql(stmt);
        let page = f.read();
        assert_eq!(page["status"], status);
        assert!(page.get("report").is_none());
        assert!(!f.run(target.clone()).ok);
    }
}

#[test]
fn r426_cannot_use_old_head_revision_or_past_deadline_even_during_rate_limit() {
    let f = fixture();
    f.publish(1);
    let query: Query = serde_json::from_value(f.target.clone()).unwrap();
    let mut link = query
        .link(&f.owner.store_guard().unwrap(), "desktop-human")
        .unwrap();
    let reports = f.owner.pr_reports.0.lock().unwrap();
    let read = |link: &Link, at: i64| {
        query
            .page(link, reports.get(KEY), f.owner.vault_epoch(), at)
            .unwrap()["status"]
            .clone()
    };
    link.due = Some(f.at + 3600_000);
    assert_eq!(read(&link, f.at - 1), "waiting");
    assert_eq!(read(&link, f.at + MAX_AGE - 1), "observed");
    assert_eq!(read(&link, f.at + MAX_AGE), "waiting");
    link.due = Some(f.at + 30_000);
    assert_eq!(read(&link, f.at + 30_000), "waiting");
    link.head = "b".repeat(40);
    assert_eq!(read(&link, f.at), "waiting");
}

#[test]
fn r426_vault_lock_revokes_existing_and_late_observations_after_unlock() {
    let f = fixture();
    f.publish(0);
    let page = f.read();
    assert_eq!(page["report"]["total"], 0);
    let old = f.owner.vault_epoch();
    f.owner.on_vault_locked(f.at + 1).unwrap();
    assert!(!f.run(f.target.clone()).ok);
    assert!(f.owner.pr_reports.0.lock().unwrap().is_empty());
    f.owner.on_vault_unlocked();
    f.owner
        .pr_reports
        .publish(&f.owner, &f.watch, Some(f.at), Some(snapshot(1)), old, f.at);
    assert!(f.owner.pr_reports.0.lock().unwrap().is_empty());
    assert!(f.read().get("report").is_none());
}

#[test]
fn r426_publication_is_bounded_and_failed_or_replaced_observations_are_evicted() {
    let mut f = fixture();
    let epoch = f.owner.vault_epoch();
    for i in 0..=KEEP {
        f.watch.key = format!("org/repo#{}", i + 1);
        f.owner.pr_reports.publish(
            &f.owner,
            &f.watch,
            Some(f.at + i as i64),
            Some(snapshot(1)),
            epoch,
            f.at + i as i64,
        );
    }
    {
        let rows = f.owner.pr_reports.0.lock().unwrap();
        assert_eq!(rows.len(), KEEP);
        assert!(!rows.contains_key("org/repo#1"));
    }
    f.owner
        .pr_reports
        .publish(&f.owner, &f.watch, None, None, epoch, f.at + 200);
    assert!(
        !f.owner
            .pr_reports
            .0
            .lock()
            .unwrap()
            .contains_key(&f.watch.key)
    );
    f.owner.pr_reports.publish(
        &f.owner,
        &f.watch,
        Some(f.at),
        Some(snapshot(1)),
        epoch,
        f.at + 200 + MAX_AGE,
    );
    assert_eq!(f.owner.pr_reports.0.lock().unwrap().len(), 1);
}
#[tokio::test]
#[ignore = "Hosted native loopback transport and poll transaction"]
async fn orchestration_native_pr_watch_keeps_only_complete_same_head_reports() {
    use axum::{Json, Router, routing::get};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let f = fixture();
    let partial = Arc::new(AtomicBool::new(false));
    let broken = partial.clone();
    let app = Router::new()
        .route(
            "/repos/org/repo/pulls/9",
            get(|| async {
                Json(json!({"state":"open","merged":false,"head":{"sha":"a".repeat(40)}}))
            }),
        )
        .route(
            &format!("/repos/org/repo/commits/{}/check-runs", "a".repeat(40)),
            get(move || {
                let total = if broken.load(Ordering::SeqCst) { 2 } else { 1 };
                async move { Json(json!({"total_count":total,"check_runs":[check(1)]})) }
            }),
        )
        .route(
            "/repos/org/repo/pulls/9/reviews",
            get(|| async { Json(json!([])) }),
        )
        .route(
            "/repos/org/repo/issues/9/comments",
            get(|| async { Json(json!([])) }),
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
    for (bad, expected) in [(false, "observed"), (true, "failed"), (false, "observed")] {
        partial.store(bad, Ordering::SeqCst);
        f.sql("UPDATE pr_poll_state SET due_ms=0");
        assert_eq!(
            super::super::sweep(&f.owner, &client, Some(&base), now_ms()).await,
            1
        );
        let view = f.read();
        assert_eq!(view["status"], expected);
        if bad {
            assert!(view.get("report").is_none());
            assert_eq!(view["failures"], 1);
        } else {
            assert_eq!(view["report"]["totals"]["passed"], 1);
            assert_eq!(view["report"]["checks"][0]["name"], "Build 1");
            assert_eq!(view["failures"], 0);
        }
        f.owner.with_store(|s|{
            let state:(i64,i64,Option<String>)=s.conn.query_row(
                "SELECT (SELECT COUNT(*) FROM runs),(SELECT COUNT(*) FROM pr_revision_queue),review_cursor FROM pr_watches WHERE pr_key=?1",
                [KEY],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
            assert_eq!(state,(1,0,None));Ok(())
        }).unwrap();
    }
    server.abort();
    let _ = server.await;
}
