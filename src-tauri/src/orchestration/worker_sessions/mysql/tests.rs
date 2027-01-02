use super::*;
use serde_json::{Value, json};

pub(super) fn entry() -> Value {
    json!({"id":"mysql_geometry","engine":"mysql","environment":"development","classification":"internal",
        "sessionId":"feab64e5-9bdb-43ec-b9dd-c92a5154e97f","credentialId":"9cb3e4a7-a9f4-4400-88c8-0adb1ec84786",
        "host":"127.0.0.1","port":3306,"serverMajor":8,"database":"geometry","schema":"geometry",
        "principal":"shape_reader","table":"shapes","columns":["shape_id","name"],
        "mysql":{"serverVersion":"8.0.43-0ubuntu0.24.04.1","serverUuid":"3466e23e-f4bc-4ee7-8475-015ce3b9b737","accountHost":"127.0.0.1"}})
}

#[test]
fn r133_mysql_requires_per_engine_pins_and_rejects_other_products_or_system_schemas() {
    let valid = entry();
    let parse = |v| super::super::catalog::parse(&json!([v]).to_string());
    let target = parse(valid.clone()).unwrap().remove(0);
    assert!(trusted_root(&target).unwrap().is_none());
    assert_eq!(target.preview()["mysql"], valid["mysql"]);
    for patch in [
        json!({"mysql":null}),
        json!({"serverMajor":10}),
        json!({"engine":"postgresql","serverMajor":16}),
        json!({"principal":"root"}),
        json!({"schema":"other"}),
        json!({"database":"sys","schema":"sys"}),
        json!({"database":"mysql","schema":"mysql"}),
    ] {
        let mut altered = valid.clone();
        altered
            .as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        assert!(parse(altered).is_err(), "{patch}");
    }
    for (key, value) in [
        ("accountHost", "%"),
        ("accountHost", "x@y"),
        ("serverUuid", "unknown"),
        ("serverVersion", "8.1.0"),
        ("serverVersion", "8.0.44-MariaDB"),
        ("serverVersion", "8.4.x"),
        ("rootSha256", "abcdef"),
    ] {
        let mut altered = valid.clone();
        altered["mysql"][key] = json!(value);
        assert!(parse(altered).is_err(), "{key}");
    }
    let mut rotated = valid.clone();
    rotated["mysql"]["serverVersion"] = json!("8.4.1");
    assert_ne!(target.digest(), parse(rotated).unwrap()[0].digest());
}

#[test]
fn r133_mysql_binds_only_columns_and_never_serializes_rows_or_private_ca_data() {
    let marker = uuid::Uuid::new_v4();
    assert!(statement(0, marker).is_err());
    assert!(statement(129, marker).is_err());
    let sql = statement(3, marker).unwrap().0;
    assert_eq!(sql.matches('?').count(), 5);
    assert_eq!(sql.matches(&marker.to_string()).count(), 2);
    assert!(!sql.to_ascii_lowercase().contains("column_default"));
    assert_eq!(category("binary").unwrap(), "binary");
    assert_eq!(category("int").unwrap(), "integer");
    assert!(category("enum").is_err());
    let raw = "-----BEGIN CERTIFICATE-----\nexample\n-----END CERTIFICATE-----\n";
    let hash = hex::encode(Sha256::digest(raw.as_bytes()));
    assert!(root_pem(raw, &hash).is_ok());
    assert!(root_pem(raw.trim(), &hash).is_err());
    let chain = raw.repeat(2);
    assert!(root_pem(&chain, &hex::encode(Sha256::digest(chain.as_bytes()))).is_err());
}

pub(super) async fn cancel_on_fixture(
    review: &Review,
    stop: CancellationToken,
    interrupt: impl FnOnce() + Send + 'static,
) {
    let mut channel = Channel::open(review, Phase::Read).await.unwrap();
    let identity = begin(&mut channel.conn, review).await.unwrap();
    let marker = uuid::Uuid::new_v4();
    let stopper = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        interrupt();
    });
    let statement = AssertSqlSafe(format!(
        "SELECT 1 WHERE SLEEP(10)=0 AND '{marker}'='{marker}'"
    ));
    let before = std::time::Instant::now();
    let result = read_query(
        review,
        &identity,
        &stop,
        marker,
        query(statement).fetch_all(&mut channel.conn),
    )
    .await;
    stopper.await.unwrap();
    assert!(
        matches!(result, Err(Cancelled)),
        "requires 1317 from the original statement"
    );
    assert!(before.elapsed() < Duration::from_millis(2800));
    rollback(channel).await.unwrap();
}
