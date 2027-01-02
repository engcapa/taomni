use super::*;
use crate::orchestration::worker_sessions::mariadb;

#[test]
fn r1066_maria_only_queries_metadata_with_all_pins_and_an_opaque_statement_marker() {
    let marker = Uuid::new_v4();
    for n in [0, 33, usize::MAX] {
        assert!(statement(n, marker).is_err())
    }
    for n in [1, 17, 32] {
        let sql = statement(n, marker).unwrap().0;
        assert_eq!(sql.matches('?').count(), n + 4);
        assert_eq!(sql.matches(&marker.to_string()).count(), 2);
        for must in [
            "information_schema.COLUMNS",
            "information_schema.PARTITIONS",
            "TABLE_COMMENT",
            "CREATE_TIME",
            "IS_GENERATED='NEVER'",
            "LIMIT 33",
            "t.ENGINE='InnoDB'",
        ] {
            assert!(sql.contains(must));
        }
        for denied in [
            "SELECT *",
            "COLUMN_DEFAULT",
            "GENERATION_EXPRESSION",
            "geometry",
            "shape_reader",
            "shapes",
        ] {
            assert!(!sql.contains(denied));
        }
    }
    for key in [
        "QUERY_ID",
        "ID=?",
        "USER=BINARY ?",
        "DB=BINARY ?",
        "LOCATE(?,INFO)>0",
        "LIMIT 2",
    ] {
        assert!(CURRENT.contains(key))
    }
}

#[test]
fn r1066_maria_drops_incomplete_or_unrepresentable_projections_and_uses_enrollment_order() {
    let target = serde_json::from_value(mariadb::example()).unwrap();
    let row = |name: &str, ty: &str, nullable: &str| {
        (name.to_owned(), ty.to_owned(), nullable.to_owned())
    };
    let id = row("shape_id", "int", "NO");
    let name = row("name", "varchar", "YES");
    assert_eq!(
        decode(&target, vec![name.clone(), id.clone()]).unwrap(),
        vec![
            ("shape_id".to_string(), "integer", false),
            ("name".to_string(), "text", true)
        ]
    );
    for other in [
        id.clone(),
        row("secret", "varchar", "YES"),
        row("name", "enum", "YES"),
        row("name", "varchar", "MAYBE"),
        row("name", "json", "YES"),
    ] {
        assert!(decode(&target, vec![id.clone(), other]).is_err());
    }
    assert!(decode(&target, vec![name]).is_err());
    assert!(decode(&target, vec![]).is_err());
}

pub(super) async fn cancel_on_fixture(
    review: &Review,
    stop: CancellationToken,
    interrupt: impl FnOnce() + Send + 'static,
) {
    let mut channel = Channel::open(review, Phase::Read).await.unwrap();
    let identity = begin(&mut channel.conn, review, true).await.unwrap();
    let marker = Uuid::new_v4();
    let trigger = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        interrupt();
    });
    let sql = AssertSqlSafe(format!(
        "SELECT 1 WHERE SLEEP(10)=0 AND '{marker}'='{marker}'"
    ));
    let now = std::time::Instant::now();
    let outcome = watch_query(
        review,
        &stop,
        query(sql).fetch_all(&mut channel.conn),
        interrupt(review, &identity, marker),
    )
    .await;
    trigger.await.unwrap();
    assert!(
        matches!(outcome, Err(Cancelled)),
        "original query must report interruption 1317"
    );
    assert!(now.elapsed() < Duration::from_millis(2850));
    rollback(channel).await.unwrap();
}
