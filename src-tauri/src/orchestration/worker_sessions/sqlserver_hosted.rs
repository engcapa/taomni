//! Isolated SQL Server 2022 Developer on a trusted disposable Linux runner. The
//! fixture can address only the two test DNS names on local loopback.
use super::*;
const CASES: &[&str] = &[
    "columns",
    "wrong_host",
    "wrong_ca",
    "wrong_sid",
    "wrong_server",
    "wrong_broker",
    "wrong_database_id",
    "wrong_release",
    "wrong_table",
    "wrong_object_id",
    "wrong_modified",
    "wrong_type",
    "wrong_nullable",
    "missing_column",
    "wide",
    "inherited",
    "invalid_password",
    "proxy",
    "bad_proxy",
    "after",
];

fn instance(case: &str) -> Fixture {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    assert_eq!(
        std::env::var("TAOMNI_QA_SQLSERVER_DISPOSABLE").as_deref(),
        Ok("isolated-tds")
    );
    assert!(CASES.contains(&case));
    let [row]: [catalog::Target; 1] = catalog::configured().unwrap().try_into().ok().unwrap();
    let mut expected = sqlserver::example();
    expected["host"] = json!(if case == "wrong_host" {
        "unlisted.sq.test"
    } else {
        "catalog.sq.test"
    });
    expected["port"] = json!(row.port);
    expected["sqlserver"] = json!(row.sqlserver.as_ref().unwrap());
    if case == "wrong_table" {
        expected["table"] = json!("unapproved");
    }
    if case == "wide" {
        expected["principal"] = json!("sq_reader_wide");
    }
    if case == "inherited" {
        expected["principal"] = json!("sq_reader_inherited");
    }
    if case == "missing_column" {
        expected["columns"][0] = json!("missing");
    }
    assert!(row.port == 1433 && serde_json::to_value(&row).unwrap() == expected);
    use std::net::ToSocketAddrs;
    let endpoints = (row.host.as_str(), row.port)
        .to_socket_addrs()
        .unwrap()
        .collect::<Vec<_>>();
    assert!(!endpoints.is_empty() && endpoints.iter().all(|s| s.ip().is_loopback()));
    let password = zeroize::Zeroizing::new(std::env::var("TAOMNI_QA_SQLSERVER_PASSWORD").unwrap());
    assert!(password.len() >= 32);
    Fixture::setup(expected, &password)
}

async fn grant(f: &Fixture) -> String {
    let user = f.owner.subscribe("main").unwrap().subscription_id;
    let send = |cmd| execute(f.owner.clone(), "main", f.request(cmd));
    let list = send(json!({"type":"list"})).await.unwrap();
    let row = &list["targets"][0];
    assert_eq!(row["engine"], "sqlserver");
    let route = match std::env::var("TAOMNI_QA_SQLSERVER_PROXY") {
        Ok(port) => {
            let port = port.parse::<u16>().unwrap();
            assert!(port > 1024);
            json!({"mode":"custom","url":format!("http://127.0.0.1:{port}")})
        }
        Err(_) => json!({"mode":"direct"}),
    };
    let review = send(
        json!({"type":"review","targetRef":row["targetRef"],"sqlserverOwner":user,"route":route}),
    )
    .await
    .unwrap();
    redacted(&review);
    assert!(&review["target"] == row && review["sqlserverOwner"] == user);
    let start = json!({"type":"start","confirmed":true,"review":review["review"],"acknowledgeSqlserver":sqlserver_flows::consent(&review)});
    let opening = send(start.clone()).await.unwrap();
    assert!(opening["sqlserverTarget"] == row["targetRef"]);
    assert!(send(start).await.is_err());
    opening["operationId"].as_str().unwrap().to_owned()
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux SQL Server 2022 Developer on an isolated loopback database with three synthetic principals"]
async fn orchestration_native_sqlserver_bound_columns_tds_socket_cancel_and_lock() {
    let case = std::env::var("TAOMNI_QA_SQLSERVER_CASE").unwrap();
    let f = instance(&case);
    let id = grant(&f).await;
    let claim = json!({"action":SQLSERVER,"operationId":id});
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
    assert!(!f.invoke(json!({"action":PRESTO,"operationId":id})).ok);
    assert!(!f.invoke(json!({"action":TRINO,"operationId":id})).ok);
    assert!(!f.invoke(json!({"action":ACTION,"operationId":id})).ok);
    let answer = f.invoke(claim.clone()).result.unwrap();
    assert!(answer == sqlserver_flows::expected(&id));
    assert!(!f.invoke(claim).ok);
    wait(&f, &id, "consumed").await;
    if case == "columns" {
        let op = f.operation();
        let (notify, pending) = tokio::sync::oneshot::channel();
        let control = async {
            tokio::time::timeout(Duration::from_secs(12), pending)
                .await
                .unwrap()
                .unwrap();
            let result = execute(
                f.owner.clone(),
                "main",
                f.request(json!({"type":"cancel","operationId":op.id})),
            )
            .await
            .unwrap();
            assert_eq!(result["status"], "cancelling");
        };
        let (outcome, ()) = tokio::join!(
            sqlserver::cancel_probe(&op.approval, &op.stop, notify),
            control
        );
        assert!(matches!(outcome, Err(Failure::Unconfirmed)));
        op.finish("unconfirmed");
        assert_eq!(f.history()[0]["state"], "unconfirmed");
        assert!(!f.invoke(json!({"action":SQLSERVER,"operationId":op.id})).ok);
        let fresh = grant(&f).await;
        wait(&f, &fresh, "ready").await;
        f.owner.on_vault_locked(now_ms()).unwrap();
        assert!(!f.invoke(json!({"action":SQLSERVER,"operationId":fresh})).ok);
        println!(
            "SQL Server socket closed without claiming remote termination and fresh pickup revoked on lock"
        );
    }
}
