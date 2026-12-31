//! Exercise real service admission, account review and the durable intent
//! without creating any connection or transmitting an outbound request.
use super::*;
use crate::orchestration::model_gateway::limits::signal::{Kind, Signal};

fn account(f: &Fixture, window: &str, decision: Value) -> Result<Value> {
    let req = json!({"generation":"g","provider":PROVIDER,"recheck":decision});
    accounts::execute(
        &f.owner,
        window,
        f.owner.vault_epoch(),
        serde_json::from_value(req).unwrap(),
    )
}

fn decide(view: &Value, allow: bool) -> Value {
    json!({"review":view["review"],"slotRef":view["items"][0]["slotRef"],"confirmed":true,"allow":allow})
}

async fn approved(f: &Fixture) -> (review::Registration, review::Permit) {
    let (reg, rx) = review::request(f.state.clone(), prompt()).unwrap();
    let view = f.call("main", Value::Null).unwrap();
    f.call("main", f.approve(&view)).unwrap();
    (reg, rx.await.unwrap())
}

#[tokio::test]
async fn r162_limit_receipt_and_fresh_owner_review_allow_exactly_one_independent_request() {
    let f = fixture().await;
    let (first, allow) = approved(&f).await;
    let mut receipt = access::Receipt::issue(&first.challenge, &allow).unwrap();
    let revision = receipt
        .limited(&Signal::read(&HeaderMap::new(), false, now_ms()))
        .unwrap();
    receipt.classify(&revision, Kind::Quota).unwrap();
    drop(first);
    assert_eq!(f.call("main", Value::Null).unwrap()["status"], "failed");
    assert!(review::request(f.state.clone(), prompt()).is_err());
    let catalog = account(&f, "main", Value::Null).unwrap();
    assert!(!catalog.to_string().contains(KEY));
    let row = &catalog["items"][0];
    assert_eq!(row["limit"]["phase"], "review");
    assert_eq!(row["limit"]["cause"], "quota");
    assert_eq!(row["limit"]["source"], "messages");
    let arm = decide(&catalog, true);
    assert!(account(&f, "second", arm.clone()).is_err());
    let mut missing = arm.clone();
    missing["confirmed"] = json!(false);
    assert!(account(&f, "main", missing).is_err());
    let armed = account(&f, "main", arm.clone()).unwrap();
    assert_eq!(armed["items"][0]["limit"]["phase"], "armed");
    assert!(account(&f, "main", arm).is_err());
    let (cancelled, reply) = review::request(f.state.clone(), prompt()).unwrap();
    let preview = f.call("main", Value::Null).unwrap();
    assert_eq!(preview["availabilityCheck"], true);
    let paused = account(&f, "main", decide(&armed, false)).unwrap();
    assert!(f.call("main", f.approve(&preview)).is_err());
    drop(cancelled);
    assert!(reply.await.is_err());
    let new = account(&f, "main", decide(&paused, true)).unwrap();
    assert_ne!(new["review"], armed["review"]);
    let (second, approval) = approved(&f).await;
    let mut test = access::Receipt::issue(&second.challenge, &approval).unwrap();
    assert!(access::Receipt::issue(&second.challenge, &approval).is_err());
    let pending = account(&f, "main", Value::Null).unwrap();
    assert_eq!(pending["items"][0]["limit"]["phase"], "checking");
    assert!(account(&f, "main", decide(&pending, true)).is_err());
    test.finalize("confirmed").unwrap();
    let resumed = account(&f, "main", Value::Null).unwrap();
    assert!(resumed["items"][0]["limit"].is_null());
    drop(second);
    assert_eq!(f.call("main", Value::Null).unwrap()["status"], "confirmed");
    // Both requests still count against the original lifetime ceiling.
    assert!(review::request(f.state.clone(), prompt()).is_err());
    let rows: i64 = f
        .owner
        .store_guard()
        .unwrap()
        .conn
        .query_row(
            "SELECT COUNT(*) FROM effects WHERE kind='model.request'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 2);
}

#[tokio::test]
async fn r162_overlapping_throttle_fences_an_already_approved_model_send_without_touching_budgets()
{
    let f = fixture().await;
    let (reg, approval) = approved(&f).await;
    let now = now_ms();
    let scope = &reg.challenge.access.limits;
    let mut headers = HeaderMap::new();
    headers.insert("retry-after", "180".parse().unwrap());
    f.owner
        .commit(|s| {
            let revision = scope.observe(s, "other", &Signal::read(&headers, false, now))?;
            scope.classify(s, &revision, Kind::Rate, now)
        })
        .unwrap();
    let prior = f
        .owner
        .store_guard()
        .unwrap()
        .query_budget_status("account:one")
        .unwrap();
    assert!(access::Receipt::issue(&reg.challenge, &approval).is_err());
    drop(reg);
    let state = account(&f, "main", Value::Null).unwrap();
    assert_eq!(state["items"][0]["limit"]["phase"], "waiting");
    assert_eq!(state["items"][0]["limit"]["retryAtMs"], now + 180000);
    assert!(account(&f, "main", decide(&state, true)).is_err());
    assert!(review::request(f.state.clone(), prompt()).is_err());
    let s = f.owner.store_guard().unwrap();
    assert_eq!(
        s.query_budget_status("account:one").unwrap().reserved_nano,
        prior.reserved_nano
    );
    let sent: bool = s
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM effects WHERE kind='model.request')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!sent);
}

#[tokio::test]
async fn r162_waiting_claim_reserves_nothing_until_a_known_deadline_and_emits_once() {
    let f = fixture().await;
    let now = now_ms();
    let mut headers = HeaderMap::new();
    headers.insert("retry-after", "45".parse().unwrap());
    let scope = f.state.current().unwrap().limits;
    f.owner
        .commit(|s| {
            let revision = scope.observe(s, "rate", &Signal::read(&headers, false, now))?;
            scope.classify(s, &revision, Kind::Rate, now)?;
            let plan = vec!["worktree:read".to_string(), "model.request".to_string()];
            let input = CreateRunParams {
                project_id: "fixture".into(),
                base_ref: "main".into(),
                objective: "wait".into(),
                lead_agent: f.state.manifest.agent().into(),
                policy_ref: None,
            };
            let (run, task, _) = s.create_scoped_plan("desktop-human", &input, &plan[1..], now)?;
            s.narrow_plan_scope(&run, &plan)?;
            s.approve_or_cancel_plan(
                &run,
                "desktop-human",
                "approve",
                Some("fixture"),
                Some("main"),
                Some(&plan),
                now,
            )?;
            crate::orchestration::run_budget::configure(
                s,
                &format!("run:{run}"),
                100,
                &json!({"turnNano":"15","turnMode":"reserve"}),
            )?;
            let before = s.query_budget_status("account:one")?;
            assert!(billing_admission::claim(s, true, now)?.is_none());
            let blocked: String = s
                .conn
                .query_row(
                    "SELECT reason FROM budget_blocks WHERE task_id=?1",
                    [&task],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(blocked, "orch.error.providerLimited");
            let seq = s.watermark_seq().unwrap();
            assert!(billing_admission::claim(s, true, now + 44999)?.is_none());
            assert_eq!(s.watermark_seq().unwrap(), seq);
            assert_eq!(
                before.reserved_nano,
                s.query_budget_status("account:one")?.reserved_nano
            );
            let (fresh, _) =
                billing_admission::claim(s, true, now + 45000)?.expect("known wait ended");
            assert_eq!(fresh.task_id, task);
            assert_eq!(s.query_budget_status("account:one")?.reserved_nano, "35");
            Ok(())
        })
        .unwrap();
}

#[tokio::test]
#[ignore = "Hosted Linux only. Disposable HTTP loopback and native response handling"]
async fn orchestration_native_provider_limit_wire_receipt() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    for (code, body, kind) in [
        (
            429,
            r#"{"error":{"type":"rate_limit_error","message":"fixture-private-body"}}"#,
            "rate",
        ),
        (
            429,
            r#"{"error":{"type":"rate_limit_error","details":{"error_code":"enforced_spend_limit_reached"}}}"#,
            "quota",
        ),
        (429, "not-json", "unknown"),
        (503, "fixture-private-body", "unknown"),
        (529, "fixture-private-body", "unknown"),
    ] {
        let f = fixture().await;
        let (registration, permit) = approved(&f).await;
        let mut receipt = access::Receipt::issue(&registration.challenge, &permit).unwrap();
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let addr = listener.local_addr().unwrap();
        let peer = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                assert!(request.len() < 4096);
                request.push(stream.read_u8().await.unwrap());
            }
            let headers = std::str::from_utf8(&request).unwrap().to_lowercase();
            assert!(!headers.contains("authorization") && !headers.contains("api-key"));
            let reply = format!(
                "HTTP/1.1 {code} Unavailable\r\nRetry-After: 120\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(reply.as_bytes()).await.unwrap();
        });
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        // No worker or API keys are used for this transport-only GET.
        let mut response = client.get(format!("http://{addr}/")).send().await.unwrap();
        peer.await.unwrap();
        let state = if code == 429 {
            relay::record_limit(&mut receipt, &mut response, false)
                .await
                .unwrap();
            "failed"
        } else {
            assert!(receipt.unavailable(&response).unwrap());
            "unknown"
        };
        drop(registration);
        assert_eq!(f.call("main", Value::Null).unwrap()["status"], state);
        let view = account(&f, "main", Value::Null).unwrap();
        let hold = &view["items"][0]["limit"];
        assert_eq!(hold["phase"], "waiting");
        assert_eq!(hold["cause"], kind);
        if code == 429 {
            assert!(hold["outage"].is_null());
        } else {
            assert_eq!(hold["outage"]["status"], code);
        }
        assert_eq!(
            hold["retryAtMs"].as_i64().unwrap() - hold["observedAtMs"].as_i64().unwrap(),
            120000
        );
        assert!(!view.to_string().contains("fixture-private-body"));
        assert!(review::request(f.state.clone(), prompt()).is_err());
        let rows: i64 = f
            .owner
            .store_guard()
            .unwrap()
            .conn
            .query_row(
                "SELECT COUNT(*) FROM effects WHERE kind='model.request' AND state=?1",
                [state],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(rows, 1);
    }
}

#[path = "unavailable_receipt_tests.rs"]
mod unavailable;
