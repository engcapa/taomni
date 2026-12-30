//! Isolated 26.3 HTTPS on a trusted disposable Linux runner. The
//! fixture can address only the two test DNS names on local loopback.
use super::*;
const CASES: &[&str] = &[
    "columns",
    "wrong_host",
    "wrong_leaf",
    "wrong_ca",
    "wrong_release",
    "wrong_profile",
    "wrong_server",
    "wrong_database",
    "wrong_table",
    "wrong_revision",
    "wrong_type",
    "missing_column",
    "wide",
    "proxy",
    "bad_proxy",
    "after",
];

fn instance(case: &str) -> Fixture {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    assert_eq!(
        std::env::var("TAOMNI_QA_CLICKHOUSE_DISPOSABLE").as_deref(),
        Ok("isolated-https")
    );
    assert!(CASES.contains(&case));
    let [row]: [catalog::Target; 1] = catalog::configured().unwrap().try_into().ok().unwrap();
    let mut expected = clickhouse::example();
    expected["host"] = json!(if case == "wrong_host" {
        "unlisted.ch.test"
    } else {
        "catalog.ch.test"
    });
    expected["port"] = json!(row.port);
    expected["clickhouse"] = json!(row.clickhouse.as_ref().unwrap());
    if case == "wide" {
        expected["principal"] = json!("ch_reader_wide");
    }
    if case == "missing_column" {
        expected["columns"][0] = json!("missing");
    }
    assert!(row.port > 1024 && serde_json::to_value(&row).unwrap() == expected);
    use std::net::ToSocketAddrs;
    let endpoints = (row.host.as_str(), row.port)
        .to_socket_addrs()
        .unwrap()
        .collect::<Vec<_>>();
    assert!(!endpoints.is_empty() && endpoints.iter().all(|s| s.ip().is_loopback()));
    let password = zeroize::Zeroizing::new(std::env::var("TAOMNI_QA_CLICKHOUSE_PASSWORD").unwrap());
    assert!(password.len() >= 32);
    Fixture::setup(expected, &password)
}

async fn grant(f: &Fixture) -> String {
    let user = f.owner.subscribe("main").unwrap().subscription_id;
    let send = |cmd| execute(f.owner.clone(), "main", f.request(cmd));
    let list = send(json!({"type":"list"})).await.unwrap();
    let row = &list["targets"][0];
    assert_eq!(row["engine"], "clickhouse");
    let route = match std::env::var("TAOMNI_QA_CLICKHOUSE_PROXY") {
        Ok(port) => {
            let port = port.parse::<u16>().unwrap();
            assert!(port > 1024);
            json!({"mode":"custom","url":format!("http://127.0.0.1:{port}")})
        }
        Err(_) => json!({"mode":"direct"}),
    };
    let review = send(
        json!({"type":"review","targetRef":row["targetRef"],"clickhouseOwner":user,"route":route}),
    )
    .await
    .unwrap();
    redacted(&review);
    assert!(&review["target"] == row && review["clickhouseOwner"] == user);
    let start = json!({"type":"start","confirmed":true,"review":review["review"],"acknowledgeClickhouse":clickhouse_flows::consent(&review)});
    let opening = send(start.clone()).await.unwrap();
    assert!(opening["clickhouseTarget"] == row["targetRef"]);
    assert!(send(start).await.is_err());
    opening["operationId"].as_str().unwrap().to_owned()
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux ClickHouse 26.3 HTTPS on an isolated loopback database with two synthetic principals"]
async fn orchestration_native_clickhouse_https_authority_and_exact_query_cancel() {
    let case = std::env::var("TAOMNI_QA_CLICKHOUSE_CASE").unwrap();
    let f = instance(&case);
    let id = grant(&f).await;
    let claim = json!({"action":CLICKHOUSE,"operationId":id});
    let state = match case.as_str() {
        "columns" | "proxy" | "after" => "ready",
        "bad_proxy" => "route",
        _ => "permissions",
    };
    wait(&f, &id, state).await;
    if state != "ready" {
        assert!(!f.invoke(claim).ok);
        return;
    }
    assert!(!f.invoke(json!({"action":ACTION,"operationId":id})).ok);
    let answer = f.invoke(claim.clone()).result.unwrap();
    assert!(answer == clickhouse_flows::expected(&id));
    assert!(!f.invoke(claim).ok);
    wait(&f, &id, "consumed").await;
    if case == "columns" {
        let op = f.operation();
        let control = async {
            tokio::time::sleep(Duration::from_millis(600)).await;
            let result = execute(
                f.owner.clone(),
                "main",
                f.request(json!({"type":"cancel","operationId":op.id})),
            )
            .await
            .unwrap();
            assert_eq!(result["status"], "cancelling");
        };
        let (outcome, ()) = tokio::join!(clickhouse::cancel_probe(&op.approval, &op.stop), control);
        assert!(matches!(outcome, Err(Failure::Cancelled)));
        op.finish("cancelled");
        assert!(
            !f.invoke(json!({"action":CLICKHOUSE,"operationId":op.id}))
                .ok
        );
        let fresh = grant(&f).await;
        wait(&f, &fresh, "ready").await;
        f.owner.on_vault_locked(now_ms()).unwrap();
        assert!(
            !f.invoke(json!({"action":CLICKHOUSE,"operationId":fresh}))
                .ok
        );
        println!(
            "ClickHouse exact HTTP query cancelled before timeout and fresh pickup revoked on lock"
        );
    }
}
