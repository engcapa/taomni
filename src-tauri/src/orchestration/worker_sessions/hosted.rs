//! The workflow supplies a disposable, loopback-only PostgreSQL cluster.
//! Do not reuse a developer's database or a saved production credential.
use super::*;

#[path = "clickhouse_hosted.rs"]
mod clickhouse_cases;
#[path = "foreign_key_hosted.rs"]
mod foreign_key_cases;
#[path = "hbase_flags_hosted.rs"]
mod hbase_flags_cases;
#[path = "maria_hosted.rs"]
mod maria_cases;
#[path = "oracle_hosted.rs"]
mod oracle_cases;
#[path = "panwei_hosted.rs"]
mod panwei_cases;
#[path = "presto_hosted.rs"]
mod presto_cases;
#[path = "sqlserver_hosted.rs"]
mod sqlserver_cases;
#[path = "starrocks_hosted.rs"]
mod starrocks_cases;
#[path = "relation_stats_hosted.rs"]
mod stats_cases;
#[path = "trino_hosted.rs"]
mod trino_cases;

async fn wait(f: &Fixture, id: &str, outcome: &str) {
    tokio::time::timeout(Duration::from_secs(18), async {
        loop {
            let history = execute(
                f.owner.clone(),
                "main",
                f.request(json!({"type":"history"})),
            )
            .await
            .unwrap();
            redacted(&history);
            let first = &history["items"][0];
            assert_eq!(first["operationId"], id);
            if first["state"] == outcome {
                return;
            }
            assert_eq!(first["state"], "reading");
            tokio::time::sleep(Duration::from_millis(60)).await;
        }
    })
    .await
    .expect("no terminal session receipt");
}

async fn start(f: &Fixture) -> String {
    let call = |cmd| execute(f.owner.clone(), "main", f.request(cmd));
    let list = call(json!({"type":"list"})).await.unwrap();
    let reference = &list["targets"][0]["targetRef"];
    let review = call(json!({"type":"review","targetRef":reference,"route":{"mode":"direct"}}))
        .await
        .unwrap();
    redacted(&review);
    let decision = json!({"type":"start","review":review["review"],"confirmed":true});
    let result = call(decision.clone()).await.unwrap();
    assert!(call(decision).await.is_err());
    assert_eq!(result["status"], "started");
    result["operationId"].as_str().unwrap().to_owned()
}

fn pg_server() -> (Fixture, zeroize::Zeroizing<String>) {
    pg_server_for(None)
}

fn pg_server_for(names: Option<&[&str]>) -> (Fixture, zeroize::Zeroizing<String>) {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let mut target = entry();
    if let Some(names) = names {
        target["indexes"] = json!(names);
    }
    let port = std::env::var("TAOMNI_QA_PG_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    assert!(port > 1024);
    target["port"] = json!(port);
    target["host"] = json!("127.0.0.1");
    assert!(
        catalog::configured()
            .unwrap()
            .iter()
            .map(|item| serde_json::to_value(item).unwrap())
            .eq([target.clone()])
    );
    let secret = zeroize::Zeroizing::new(std::env::var("TAOMNI_QA_PG_PASSWORD").unwrap());
    assert!(secret.len() >= 32);
    (Fixture::setup(target, &secret), secret)
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux temporary cluster with an intentionally broadened test role"]
async fn orchestration_native_postgres_denies_additional_application_grants() {
    let (f, _) = pg_server();
    let id = start(&f).await;
    wait(&f, &id, "permissions").await;
    assert!(!f.invoke(json!({"action":ACTION,"operationId":id})).ok);
    assert_eq!(f.history()[0]["state"], "permissions");
    super::diagnosis_tests::consume_failure(&f, &id);
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux temporary TLS cluster only, provisioned by the QA workflow"]
async fn orchestration_native_independent_postgres_tls_projection_cancel_and_reconnect() {
    let (f, secret) = pg_server();
    let first = start(&f).await;
    wait(&f, &first, "ready").await;
    let take = json!({"action":ACTION,"operationId":first});
    let response = f.invoke(take.clone()).result.unwrap();
    assert_eq!(
        response,
        json!({"operationId":first,"action":ACTION,"schema":"public","table":"shapes",
        "columns":[{"name":"shape_id","category":"integer","nullable":false},{"name":"name","category":"text","nullable":true}]})
    );
    assert!(!f.invoke(take).ok);
    wait(&f, &first, "consumed").await;
    let review = f.review().unwrap();
    let approved = f
        .owner
        .worker_sessions
        .take(
            f.dispatch(),
            &f.task,
            review["review"].as_str().unwrap(),
            f.owner.vault_epoch(),
        )
        .unwrap();
    postgres::check_cancellation(approved).await;
    let second = start(&f).await;
    assert_ne!(first, second);
    wait(&f, &second, "ready").await;
    let revoke = execute(
        f.owner.clone(),
        "main",
        f.request(json!({"type":"cancel","operationId":second})),
    )
    .await
    .unwrap();
    assert_eq!(revoke["status"], "revoked");
    wait(&f, &second, "revoked").await;
    assert!(!f.invoke(json!({"action":ACTION,"operationId":second})).ok);
    let all = f.history();
    assert_eq!(all.as_array().unwrap().len(), 2);
    assert!(!all.to_string().contains(secret.as_str()));
    assert!(!all.to_string().contains("shape_id"));
}

fn mysql_server(
    selection: Option<Value>,
    single_column: bool,
) -> (Fixture, zeroize::Zeroizing<String>) {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let mut target = mysql::entry();
    if single_column {
        target["columns"] = json!(["shape_id"]);
    }
    if let Some(selection) = selection {
        target["mysqlIndexes"] = selection;
    }
    let port = std::env::var("TAOMNI_QA_MYSQL_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    assert!(port > 1024);
    target["port"] = json!(port);
    let targets = catalog::configured().unwrap();
    assert_eq!(targets.len(), 1);
    let live = serde_json::to_value(&targets[0]).unwrap();
    assert!(live["mysql"]["rootSha256"].is_string());
    for field in ["serverVersion", "serverUuid", "rootSha256"] {
        target["mysql"][field] = live["mysql"][field].clone();
    }
    assert_eq!(live, target);
    let secret = zeroize::Zeroizing::new(std::env::var("TAOMNI_QA_MYSQL_PASSWORD").unwrap());
    assert!(secret.len() >= 32);
    (Fixture::setup(target, &secret), secret)
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux temporary MySQL TLS cluster with one surplus column grant"]
async fn orchestration_native_mysql_column_rejection_hands_off_only_the_permission_category() {
    // The isolated role can read two columns. This approved catalog entry
    // names just one. No change to the server privilege is needed.
    let (f, _secret) = mysql_server(None, true);
    let id = start(&f).await;
    wait(&f, &id, "permissions").await;
    assert!(!f.invoke(json!({"action":MYSQL, "operationId":id})).ok);
    assert_eq!(f.history()[0]["state"], "permissions");
    super::diagnosis_tests::mysql_columns::consume_rejection(&f, &id);
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux temporary MySQL TLS cluster only, provisioned by the QA workflow"]
async fn orchestration_native_independent_mysql_tls_projection_cancel_and_reconnect() {
    let (f, secret) = mysql_server(None, false);
    let first = start(&f).await;
    wait(&f, &first, "ready").await;
    assert!(!f.invoke(json!({"action":ACTION,"operationId":first})).ok);
    let take = json!({"action":MYSQL,"operationId":first});
    let response = f.invoke(take.clone()).result.unwrap();
    assert_eq!(
        response,
        json!({"operationId":first,"action":MYSQL,"schema":"geometry","table":"shapes",
        "columns":[{"name":"shape_id","category":"integer","nullable":false},{"name":"name","category":"text","nullable":true}]})
    );
    assert!(!f.invoke(take).ok);
    wait(&f, &first, "consumed").await;
    {
        // A shown review/token alone cannot authorize a second login.
        // Keep the original 1317, original statement and latency assertions.
        let (probe, _) = mysql_server(None, false);
        let op = probe.operation();
        let cancel = probe.request(json!({"type":"cancel","operationId":op.id}));
        let owner = probe.owner.clone();
        mysql::check_cancellation(&op.approval, op.stop.clone(), move || {
            assert_eq!(
                cancel.apply(&owner, owner.vault_epoch()).unwrap()["status"],
                "cancelling"
            );
        })
        .await;
        op.finish("cancelled");
    }
    let second = start(&f).await;
    assert_ne!(first, second);
    wait(&f, &second, "ready").await;
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(!f.invoke(json!({"action":MYSQL,"operationId":second})).ok);
    assert!(!response.to_string().contains(secret.as_str()));
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux disposable TLS Redis server only"]
async fn orchestration_native_redis_acl_exact_keys_and_typed_flag() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let port = std::env::var("TAOMNI_QA_REDIS_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    assert!(port > 1024);
    let targets = catalog::configured().unwrap();
    assert_eq!(targets.len(), 2);
    let secret = zeroize::Zeroizing::new(std::env::var("TAOMNI_QA_REDIS_PASSWORD").unwrap());
    assert!(secret.len() >= 32);
    for (index, flag) in [false, true].into_iter().enumerate() {
        let mut target = redis::entry(flag);
        target["port"] = json!(port);
        let actual = serde_json::to_value(&targets[index]).unwrap();
        assert!(actual["redis"]["rootSha256"].is_string());
        for field in ["runId", "serverVersion", "rootSha256"] {
            target["redis"][field] = actual["redis"][field].clone();
        }
        assert_eq!(target, actual);
        let f = Fixture::setup(target, &secret);
        let id = start(&f).await;
        wait(&f, &id, "ready").await;
        let (action, other) = if flag {
            (REDIS_GET, REDIS_KEYS)
        } else {
            (REDIS_KEYS, REDIS_GET)
        };
        assert!(!f.invoke(json!({"action":other,"operationId":id})).ok);
        let read = json!({"action":action,"operationId":id});
        let result = f.invoke(read.clone()).result.unwrap();
        if flag {
            assert_eq!(
                result,
                json!({"operationId":id,"action":REDIS_GET,"key":"qa_flags:review","value":false})
            );
        } else {
            assert_eq!(
                result,
                json!({"operationId":id,"action":REDIS_KEYS,"keys":["qa_flags:review"]})
            );
        }
        assert!(!f.invoke(read).ok);
        wait(&f, &id, "consumed").await;
        let second = start(&f).await;
        wait(&f, &second, "ready").await;
        f.owner.on_vault_locked(now_ms()).unwrap();
        assert!(!f.invoke(json!({"action":action,"operationId":second})).ok);
    }
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux temporary TLS cluster with explicitly named PostgreSQL indexes"]
async fn orchestration_native_postgres_index_access_requires_every_named_key_and_no_extra_fields() {
    let case = std::env::var("TAOMNI_QA_PG_INDEX_CASE").unwrap();
    assert!(matches!(
        case.as_str(),
        "by_name"
            | "hidden_key"
            | "with_expression"
            | "with_condition"
            | "with_include"
            | "with_hash"
            | "missing_key"
    ));
    let (f, secret) = pg_server_for(Some(&[case.as_str(), "shapes_pkey"]));
    let operation = start(&f).await;
    let action = json!({"action":PG_INDEXES,"operationId":operation});
    if case != "by_name" {
        wait(&f, &operation, "permissions").await;
        assert!(!f.invoke(action).ok);
        assert_eq!(f.history()[0]["state"], "permissions");
    } else {
        wait(&f, &operation, "ready").await;
        assert!(
            !f.invoke(json!({"action":ACTION,"operationId":operation}))
                .ok
        );
        let value = f.invoke(action.clone()).result.unwrap();
        assert_eq!(
            value,
            json!({"action":PG_INDEXES,"operationId":operation,"schema":"public","table":"shapes","indexes":[
                {"name":"by_name","method":"btree","columns":["name","shape_id"],"unique":false,"primary":false},
                {"name":"shapes_pkey","method":"btree","columns":["shape_id"],"unique":true,"primary":true}
            ]})
        );
        assert!(!f.invoke(action).ok);
        wait(&f, &operation, "consumed").await;
        let retry = start(&f).await;
        assert_ne!(retry, operation);
        wait(&f, &retry, "ready").await;
        f.owner.on_vault_locked(now_ms()).unwrap();
        assert!(
            !f.invoke(json!({"action":PG_INDEXES,"operationId":retry}))
                .ok
        );
        assert!(!value.to_string().contains(secret.as_str()));
    }
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted MySQL TLS role with explicit index names and reviewed key counts"]
async fn orchestration_native_mysql_indexes_check_visibility_ordinal_width_and_original_server() {
    let case = std::env::var("TAOMNI_QA_MYSQL_INDEX_CASE").unwrap();
    let (name, width) = match case.as_str() {
        "by_name" | "hidden_key" => (case.as_str(), 2),
        "changed_width" => ("by_name", 1),
        "short_name" | "with_expression" | "invisible_by_name" | "missing_key" => {
            (case.as_str(), 1)
        }
        _ => panic!("unknown hosted index case"),
    };
    let selected = json!([{"name":name,"keyParts":width},{"name":"PRIMARY","keyParts":1}]);
    let (f, secret) = mysql_server(Some(selected), false);
    let id = start(&f).await;
    let read = json!({"action":MYSQL_INDEXES,"operationId":id});
    if case != "by_name" {
        wait(&f, &id, "permissions").await;
        assert!(!f.invoke(read).ok);
        assert_eq!(f.history()[0]["state"], "permissions");
        return;
    }
    wait(&f, &id, "ready").await;
    assert!(!f.invoke(json!({"action":MYSQL,"operationId":id})).ok);
    assert!(!f.invoke(json!({"action":PG_INDEXES,"operationId":id})).ok);
    let answer = f.invoke(read.clone()).result.unwrap();
    assert_eq!(
        answer,
        json!({"operationId":id,"action":MYSQL_INDEXES,"schema":"geometry","table":"shapes","indexes":[
            {"name":"by_name","columns":["name","shape_id"],"unique":true,"primary":false,"method":"btree"},
            {"name":"PRIMARY","columns":["shape_id"],"unique":true,"primary":true,"method":"btree"}
        ]})
    );
    assert!(!answer.to_string().contains(secret.as_str()));
    assert!(!f.invoke(read).ok);
    wait(&f, &id, "consumed").await;
    let next = start(&f).await;
    assert_ne!(next, id);
    wait(&f, &next, "ready").await;
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(
        !f.invoke(json!({"action":MYSQL_INDEXES,"operationId":next}))
            .ok
    );
}

#[tokio::test(flavor = "current_thread")]
#[ignore = "Hosted Linux loopback TLS Redis counters with disposable credentials"]
async fn orchestration_native_redis_counter_group_requires_all_exact_values_and_exclusive_authority()
 {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let case = std::env::var("TAOMNI_QA_COUNTER_CASE").unwrap();
    let (last, outcome) = match case.as_str() {
        "valid" => ("total", "ready"),
        "denied" => ("other", "permissions"),
        "missing" => ("missing", "failed"),
        "prefix" | "negative_zero" | "overflow" | "empty" => ("total", "failed"),
        _ => panic!("unknown Redis integer case"),
    };
    let targets = catalog::configured().unwrap();
    assert_eq!(targets.len(), 1);
    let actual = serde_json::to_value(&targets[0]).unwrap();
    let port = std::env::var("TAOMNI_QA_REDIS_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    assert!(port > 1024);
    let mut target = redis::entry(false);
    target["port"] = json!(port);
    target["principal"] = json!("counter_reader");
    target["id"] = json!("counters");
    target["redis"]["projection"] = json!("counters");
    target["redis"]["keys"] = json!(["qa_counts:debt", format!("qa_counts:{last}")]);
    assert!(actual["redis"]["rootSha256"].is_string());
    for field in ["runId", "serverVersion", "rootSha256"] {
        target["redis"][field] = actual["redis"][field].clone();
    }
    assert_eq!(target, actual);
    let secret = zeroize::Zeroizing::new(std::env::var("TAOMNI_QA_REDIS_PASSWORD").unwrap());
    assert!(secret.len() >= 32);
    let f = Fixture::setup(target, &secret);
    let id = start(&f).await;
    wait(&f, &id, outcome).await;
    let read = json!({"action":REDIS_COUNTERS,"operationId":id});
    let history = f.history().to_string();
    for field in [
        "qa_counts:",
        "counter_reader",
        "922337203685477580",
        secret.as_str(),
    ] {
        assert!(!history.contains(field));
    }
    for other in [REDIS_GET, REDIS_KEYS] {
        assert!(!f.invoke(json!({"action":other,"operationId":id})).ok);
    }
    if outcome != "ready" {
        assert!(!f.invoke(read).ok);
        assert_eq!(f.history()[0]["state"], outcome);
        return;
    }
    let result = f.invoke(read.clone()).result.unwrap();
    assert_eq!(
        result,
        json!({"operationId":id,"action":REDIS_COUNTERS,"counters":[
        {"key":"qa_counts:debt","value":"-9223372036854775808"},
        {"key":"qa_counts:total","value":"9223372036854775807"}]})
    );
    assert!(!f.invoke(read).ok);
    wait(&f, &id, "consumed").await;
    let second = start(&f).await;
    wait(&f, &second, "ready").await;
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(
        !f.invoke(json!({"action":REDIS_COUNTERS,"operationId":second}))
            .ok
    );
}

#[path = "redis_hash_hosted.rs"]
mod redis_hash_hosted;

#[path = "redis_set_hosted.rs"]
mod redis_set_hosted;

#[path = "redis_score_hosted.rs"]
mod redis_score_hosted;

#[path = "hbase_hosted.rs"]
mod hbase_hosted;
