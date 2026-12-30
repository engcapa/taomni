//! Trusted isolated Linux service and Kerberos HBase cluster. No credentials
//! for a general-purpose client, SQL or shell reach this test.
use super::*;
const CASES: &[&str] = &[
    "flags",
    "wrong_host",
    "wrong_ca",
    "wrong_leaf",
    "wrong_service",
    "wrong_role",
    "wrong_cluster",
    "changed_table",
    "changed_key",
    "changed_name",
    "changed_order",
    "changed_principal",
    "proxy",
    "bad_proxy",
    "after",
    "interrupt",
];
fn instance(case: &str) -> Fixture {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    assert_eq!(
        std::env::var("TAOMNI_QA_HBASE_FLAGS_DISPOSABLE").as_deref(),
        Ok("isolated-kerberos")
    );
    assert!(CASES.contains(&case));
    let [row]: [catalog::Target; 1] = catalog::configured().unwrap().try_into().ok().unwrap();
    let mut expected = hbase_flags::example();
    expected["host"] = json!(if case == "wrong_host" {
        "unlisted.hb.test"
    } else {
        "flags.hb.test"
    });
    expected["serverMajor"] = json!(0);
    let pin = json!(row.hbase_flags.as_ref().unwrap());
    for k in [
        "clusterId",
        "serviceId",
        "principalSha256",
        "rootSha256",
        "certificateSha256",
        "tokenSha256",
    ] {
        expected["hbaseFlags"][k] = pin[k].clone();
    }
    match case {
        "wrong_role" => expected["principal"] = json!("hb_other"),
        "changed_table" => expected["hbaseFlags"]["table"] = json!("flags_other"),
        "changed_name" => expected["hbaseFlags"]["cells"][0]["name"] = json!("status_other"),
        "changed_key" => expected["hbaseFlags"]["cells"][0]["row"] = json!("flag_other"),
        "changed_order" => expected["hbaseFlags"]["cells"]
            .as_array_mut()
            .unwrap()
            .reverse(),
        _ => {}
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
    assert_eq!(row["engine"], "hbase");
    let route = match std::env::var("TAOMNI_QA_HBASE_FLAGS_PROXY") {
        Ok(port) => {
            let port = port.parse::<u16>().unwrap();
            assert!(port > 1024);
            json!({"mode":"custom","url":format!("http://127.0.0.1:{port}")})
        }
        Err(_) => json!({"mode":"direct"}),
    };
    let cmd = json!({"type":"review","targetRef":row["targetRef"],"flagsOwner":user,"route":route});
    let mut review = send(cmd.clone()).await.unwrap();
    if review["status"] == "readerTokenRequired" {
        let token = zeroize::Zeroizing::new(std::env::var("TAOMNI_QA_HBASE_FLAGS_TOKEN").unwrap());
        let bind = json!({"type":"bindHbaseFlagsReader","decision":{"review":review["review"],
            "targetRef":row["targetRef"],"flagsOwner":user,"confirmed":true,"serviceOnly":true,"scopeSha256":row["scopeSha256"],
            "serviceId":row["hbaseFlags"]["serviceId"],"tokenSha256":row["hbaseFlags"]["tokenSha256"],"token":token.as_str()}});
        let accepted = send(bind.clone()).await.unwrap();
        assert!(
            accepted["status"] == "readerBound" && !accepted.to_string().contains(token.as_str())
        );
        assert!(send(bind).await.is_err());
        review = send(cmd).await.unwrap();
    }
    redacted(&review);
    assert!(&review["target"] == row && review["flagsOwner"] == user);
    let start = json!({"type":"start","confirmed":true,"review":review["review"],"acknowledgeFlags":hbase_flags_flows::consent(&review)});
    let opening = send(start.clone()).await.unwrap();
    assert!(opening["flagsTarget"] == row["targetRef"]);
    assert!(send(start).await.is_err());
    opening["operationId"].as_str().unwrap().to_owned()
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux dedicated loopback HBase public status service with private Kerberos cluster"]
async fn orchestration_native_hbase_public_flags_https_kerberos_cancel_and_lock() {
    let case = std::env::var("TAOMNI_QA_HBASE_FLAGS_CASE").unwrap();
    let f = instance(&case);
    let id = grant(&f).await;
    let claim = json!({"action":HBASE_FLAGS,"operationId":id});
    let state = match case.as_str() {
        "flags" | "proxy" | "after" | "interrupt" => "ready",
        "bad_proxy" => "route",
        "wrong_host" | "wrong_ca" | "wrong_leaf" => "permissions",
        _ => "unconfirmed",
    };
    wait(&f, &id, state).await;
    if state != "ready" {
        assert!(!f.invoke(claim).ok);
        return;
    }
    assert!(!f.invoke(json!({"action":HBASE_GET,"operationId":id})).ok);
    assert!(!f.invoke(json!({"action":TRINO,"operationId":id})).ok);
    assert!(!f.invoke(json!({"action":ACTION,"operationId":id})).ok);
    let answer = f.invoke(claim.clone()).result.unwrap();
    assert!(answer == hbase_flags_flows::expected(&id));
    assert!(!f.invoke(claim).ok);
    wait(&f, &id, "consumed").await;
    if case == "after" {
        let fresh = grant(&f).await;
        wait(&f, &fresh, "ready").await;
        f.owner.on_vault_locked(now_ms()).unwrap();
        assert!(
            !f.invoke(json!({"action":HBASE_FLAGS,"operationId":fresh}))
                .ok
        );
        println!("HBase fresh pickup revoked on lock");
    }
    if case == "interrupt" {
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
            hbase_flags::cancel_probe(&op.approval, &op.stop, notify),
            control
        );
        assert!(matches!(outcome, Err(Failure::Unconfirmed)));
        op.finish("unconfirmed");
        assert_eq!(f.history()[0]["state"], "unconfirmed");
        assert!(
            !f.invoke(json!({"action":HBASE_FLAGS,"operationId":op.id}))
                .ok
        );
        println!("HBase desktop requested cancellation and did not claim remote termination");
    }
}
