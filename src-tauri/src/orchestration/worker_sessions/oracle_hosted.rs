//! Isolated Oracle 19c read-only catalog service on a trusted disposable Linux runner. The
//! fixture can address only the two test DNS names on local loopback.
use super::*;
const CASES: &[&str] = &[
    "columns",
    "wrong_host",
    "wrong_ca",
    "wrong_leaf",
    "wrong_service",
    "wrong_role",
    "wrong_pdb",
    "wrong_release",
    "changed_table",
    "changed_type",
    "changed_nullable",
    "changed_order",
    "changed_user",
    "changed_object",
    "changed_stamp",
    "proxy",
    "bad_proxy",
    "after",
];
fn instance(case: &str) -> Fixture {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    assert_eq!(
        std::env::var("TAOMNI_QA_ORACLE_DISPOSABLE").as_deref(),
        Ok("isolated-tcps")
    );
    assert!(CASES.contains(&case));
    let [row]: [catalog::Target; 1] = catalog::configured().unwrap().try_into().ok().unwrap();
    let mut expected = oracle::example();
    expected["host"] = json!(if case == "wrong_host" {
        "unlisted.or.test"
    } else {
        "catalog.or.test"
    });
    expected["port"] = json!(row.port);
    expected["oracle"] = json!(row.oracle.as_ref().unwrap());
    if case == "changed_table" {
        expected["table"] = json!("unapproved")
    }
    if case == "changed_order" {
        expected["columns"] = json!(["name", "shape_id"])
    }
    if case == "wrong_role" {
        expected["principal"] = json!("or_other")
    }
    assert!(row.port == 9443 && serde_json::to_value(&row).unwrap() == expected);
    use std::net::ToSocketAddrs;
    let endpoints = (row.host.as_str(), row.port)
        .to_socket_addrs()
        .unwrap()
        .collect::<Vec<_>>();
    assert!(!endpoints.is_empty() && endpoints.iter().all(|s| s.ip().is_loopback()));
    Fixture::setup(expected, "")
}

async fn grant(f: &Fixture) -> String {
    let user = f.owner.subscribe("main").unwrap().subscription_id;
    let send = |cmd| execute(f.owner.clone(), "main", f.request(cmd));
    let list = send(json!({"type":"list"})).await.unwrap();
    let row = &list["targets"][0];
    assert_eq!(row["engine"], "oracle");
    let route = match std::env::var("TAOMNI_QA_ORACLE_PROXY") {
        Ok(port) => {
            let port = port.parse::<u16>().unwrap();
            assert!(port > 1024);
            json!({"mode":"custom","url":format!("http://127.0.0.1:{port}")})
        }
        Err(_) => json!({"mode":"direct"}),
    };
    let cmd =
        json!({"type":"review","targetRef":row["targetRef"],"oracleOwner":user,"route":route});
    let mut review = send(cmd.clone()).await.unwrap();
    if review["status"] == "readerTokenRequired" {
        let token = zeroize::Zeroizing::new(std::env::var("TAOMNI_QA_ORACLE_TOKEN").unwrap());
        let bind = json!({"type":"bindOracleReader","decision":{"review":review["review"],
            "targetRef":row["targetRef"],"oracleOwner":user,"confirmed":true,"serviceOnly":true,
            "serviceId":row["oracle"]["serviceId"],"tokenSha256":row["oracle"]["tokenSha256"],"token":token.as_str()}});
        let accepted = send(bind.clone()).await.unwrap();
        assert!(
            accepted["status"] == "readerBound" && !accepted.to_string().contains(token.as_str())
        );
        assert!(send(bind).await.is_err());
        review = send(cmd).await.unwrap();
    }
    redacted(&review);
    assert!(&review["target"] == row && review["oracleOwner"] == user);
    let start = json!({"type":"start","confirmed":true,"review":review["review"],"acknowledgeOracle":oracle_flows::consent(&review)});
    let opening = send(start.clone()).await.unwrap();
    assert!(opening["oracleTarget"] == row["targetRef"]);
    assert!(send(start).await.is_err());
    opening["operationId"].as_str().unwrap().to_owned()
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux Oracle 19c read-only catalog service on an isolated loopback database with one disposable service login"]
async fn orchestration_native_oracle_bound_metadata_https_tcps_cancel_and_lock() {
    let case = std::env::var("TAOMNI_QA_ORACLE_CASE").unwrap();
    let f = instance(&case);
    let id = grant(&f).await;
    let claim = json!({"action":ORACLE,"operationId":id});
    let state = match case.as_str() {
        "columns" | "proxy" | "after" => "ready",
        "bad_proxy" => "route",
        "wrong_host" | "wrong_ca" | "wrong_leaf" => "permissions",
        _ => "unconfirmed",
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
    assert!(answer == oracle_flows::expected(&id));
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
            oracle::cancel_probe(&op.approval, &op.stop, notify),
            control
        );
        assert!(matches!(outcome, Err(Failure::Unconfirmed)));
        op.finish("unconfirmed");
        assert_eq!(f.history()[0]["state"], "unconfirmed");
        assert!(!f.invoke(json!({"action":ORACLE,"operationId":op.id})).ok);
        let fresh = grant(&f).await;
        wait(&f, &fresh, "ready").await;
        f.owner.on_vault_locked(now_ms()).unwrap();
        assert!(!f.invoke(json!({"action":ORACLE,"operationId":fresh})).ok);
        println!(
            "Oracle desktop cancelled without claiming remote termination and fresh pickup revoked on lock"
        );
    }
}
