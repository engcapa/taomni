//! Isolated 0.300 HTTPS on a trusted disposable Linux runner. The
//! fixture can address only the two test DNS names on local loopback.
use super::*;
const CASES: &[&str] = &[
    "columns",
    "wrong_host",
    "wrong_leaf",
    "wrong_ca",
    "wrong_table",
    "wrong_node",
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
        std::env::var("TAOMNI_QA_PRESTO_DISPOSABLE").as_deref(),
        Ok("isolated-https")
    );
    assert!(CASES.contains(&case));
    let [row]: [catalog::Target; 1] = catalog::configured().unwrap().try_into().ok().unwrap();
    let mut expected = presto::example();
    expected["host"] = json!(if case == "wrong_host" {
        "unlisted.ps.test"
    } else {
        "catalog.ps.test"
    });
    expected["port"] = json!(row.port);
    expected["presto"] = json!(row.presto.as_ref().unwrap());
    if case == "wrong_table" {
        expected["table"] = json!("unapproved");
    }
    if case == "wide" {
        expected["principal"] = json!("ps_reader_wide");
    }
    if case == "inherited" {
        expected["principal"] = json!("ps_reader_inherited");
    }
    if case == "missing_column" {
        expected["columns"][0] = json!("missing");
    }
    assert!(row.port == 8443 && serde_json::to_value(&row).unwrap() == expected);
    use std::net::ToSocketAddrs;
    let endpoints = (row.host.as_str(), row.port)
        .to_socket_addrs()
        .unwrap()
        .collect::<Vec<_>>();
    assert!(!endpoints.is_empty() && endpoints.iter().all(|s| s.ip().is_loopback()));
    let password = zeroize::Zeroizing::new(std::env::var("TAOMNI_QA_PRESTO_PASSWORD").unwrap());
    assert!(password.len() >= 32);
    Fixture::setup(expected, &password)
}

async fn grant(f: &Fixture) -> String {
    let user = f.owner.subscribe("main").unwrap().subscription_id;
    let send = |cmd| execute(f.owner.clone(), "main", f.request(cmd));
    let list = send(json!({"type":"list"})).await.unwrap();
    let row = &list["targets"][0];
    assert_eq!(row["engine"], "presto");
    let route = match std::env::var("TAOMNI_QA_PRESTO_PROXY") {
        Ok(port) => {
            let port = port.parse::<u16>().unwrap();
            assert!(port > 1024);
            json!({"mode":"custom","url":format!("http://127.0.0.1:{port}")})
        }
        Err(_) => json!({"mode":"direct"}),
    };
    let review = send(
        json!({"type":"review","targetRef":row["targetRef"],"prestoOwner":user,"route":route}),
    )
    .await
    .unwrap();
    redacted(&review);
    assert!(&review["target"] == row && review["prestoOwner"] == user);
    let start = json!({"type":"start","confirmed":true,"review":review["review"],"acknowledgePresto":presto_flows::consent(&review)});
    let opening = send(start.clone()).await.unwrap();
    assert!(opening["prestoTarget"] == row["targetRef"]);
    assert!(send(start).await.is_err());
    opening["operationId"].as_str().unwrap().to_owned()
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux Presto 0.300 HTTPS on an isolated loopback database with three synthetic principals"]
async fn orchestration_native_presto_transaction_cancel_rollback_and_hive_metadata() {
    let case = std::env::var("TAOMNI_QA_PRESTO_CASE").unwrap();
    let f = instance(&case);
    let id = grant(&f).await;
    let claim = json!({"action":PRESTO,"operationId":id});
    let state = match case.as_str() {
        "columns" | "proxy" | "after" => "ready",
        "bad_proxy" => "route",
        // The server failed its node proof so release cannot be confirmed either.
        "wrong_node" => "unconfirmed",
        _ => "permissions",
    };
    wait(&f, &id, state).await;
    if state != "ready" {
        assert!(!f.invoke(claim).ok);
        return;
    }
    assert!(!f.invoke(json!({"action":TRINO,"operationId":id})).ok);
    assert!(!f.invoke(json!({"action":ACTION,"operationId":id})).ok);
    let answer = f.invoke(claim.clone()).result.unwrap();
    assert!(answer == presto_flows::expected(&id));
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
            presto::cancel_probe(&op.approval, &op.stop, notify),
            control
        );
        assert!(matches!(outcome, Err(Failure::Unconfirmed)));
        op.finish("unconfirmed");
        assert_eq!(f.history()[0]["state"], "unconfirmed");
        assert!(!f.invoke(json!({"action":PRESTO,"operationId":op.id})).ok);
        let fresh = grant(&f).await;
        wait(&f, &fresh, "ready").await;
        f.owner.on_vault_locked(now_ms()).unwrap();
        assert!(!f.invoke(json!({"action":PRESTO,"operationId":fresh})).ok);
        println!(
            "PrestoDB DELETE acknowledged without claiming server termination and fresh pickup revoked on lock"
        );
    }
}
