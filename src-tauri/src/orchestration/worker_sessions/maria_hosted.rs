//! A disposable loopback-only, TLS MariaDB 10.11 instance, explicitly
//! provisioned by the hosted fixture. Never use a developer's session.
use super::*;

const CASES: &[&str] = &[
    "columns",
    "wrong_id",
    "wrong_uid",
    "wrong_tag",
    "wrong_time",
    "changed_version",
    "column",
    "write",
    "table",
    "role",
    "another",
    "lost_column",
    "invisible",
    "replacement",
    "new",
    "public",
];

fn instance(case: &str) -> (Fixture, zeroize::Zeroizing<String>) {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert_eq!(std::env::var("RUNNER_OS").as_deref(), Ok("Linux"));
    assert!(CASES.contains(&case));
    let [live]: [catalog::Target; 1] = catalog::configured().unwrap().try_into().ok().unwrap();
    let port = std::env::var("TAOMNI_QA_MARIA_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    assert!(port > 1024);
    let mut target = mariadb::example();
    target["port"] = json!(port);
    target["mariadb"] = json!(live.mariadb.as_ref().unwrap());
    assert_eq!(target["mariadb"]["accountHost"], "127.0.0.1");
    assert_eq!(serde_json::to_value(live).unwrap(), target);
    let password = zeroize::Zeroizing::new(std::env::var("TAOMNI_QA_MARIA_PASSWORD").unwrap());
    assert!(password.len() >= 32);
    (Fixture::setup(target, &password), password)
}

async fn grant(f: &Fixture) -> (String, String) {
    let owner = f.owner.subscribe("main").unwrap().subscription_id;
    let send = |cmd| execute(f.owner.clone(), "main", f.request(cmd));
    let listing = send(json!({"type":"list"})).await.unwrap();
    let row = &listing["targets"][0];
    assert_eq!(row["engine"], "mariadb");
    assert!(row.get("mysql").is_none());
    let review = send(json!({"type":"review","targetRef":row["targetRef"],
        "mariadbOwner":owner,"route":{"mode":"direct"}}))
    .await
    .unwrap();
    redacted(&review);
    assert_eq!(&review["target"], row);
    assert_eq!(review["mariadbOwner"], owner);
    let start = json!({"type":"start","confirmed":true,"review":review["review"],
        "acknowledgeMariadb":maria_flows::consent(&review)});
    let opening = send(start.clone()).await.unwrap();
    assert_eq!(opening["mariadbTarget"], row["targetRef"]);
    assert!(send(start).await.is_err());
    (opening["operationId"].as_str().unwrap().to_owned(), owner)
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux MariaDB 10.11, original connection and a disposable column-only role"]
async fn orchestration_native_mariadb_separate_column_authority_identity_and_query_id_cancel() {
    let case = std::env::var("TAOMNI_QA_MARIA_CASE").unwrap();
    let (f, password) = instance(&case);
    let (id, owner) = grant(&f).await;
    let claim = json!({"action":MARIADB,"operationId":id});
    if !matches!(case.as_str(), "columns" | "new") {
        wait(&f, &id, "permissions").await;
        assert!(!f.invoke(claim).ok);
        if case == "column" {
            // The disposable reader has an unapproved third column.
            // No projection can be claimed, even by the original worker.
            super::super::diagnosis_tests::maria_columns::consume_rejection(
                &f,
                &id,
                &owner,
                "mariadbPermissions",
            );
        }
        return;
    }
    wait(&f, &id, "ready").await;
    assert!(!f.invoke(json!({"action":MYSQL,"operationId":id})).ok);
    let answer = f.invoke(claim.clone()).result.unwrap();
    assert_eq!(answer, maria_flows::expected(&id));
    assert!(!answer.to_string().contains(password.as_str()));
    assert!(!f.invoke(claim).ok);
    wait(&f, &id, "consumed").await;
    if case == "columns" {
        let pending = f.operation();
        let cancel = f.request(json!({"type":"cancel","operationId":pending.id}));
        let source = f.owner.clone();
        mysql::check_maria_cancel(&pending.approval, pending.stop.clone(), move || {
            assert_eq!(
                cancel.apply(&source, source.vault_epoch()).unwrap()["status"],
                "cancelling"
            );
        })
        .await;
        pending.finish("cancelled");
        let (again, _) = grant(&f).await;
        wait(&f, &again, "ready").await;
        f.owner.on_vault_locked(now_ms()).unwrap();
        assert!(!f.invoke(json!({"action":MARIADB,"operationId":again})).ok);
        println!(
            "MariaDB original query interrupted by ID, followed by fresh read and denied stale pickup"
        );
    }
}
