use super::*;

#[tokio::test]
#[ignore = "hosted disposable primary profile restart and backup projection"]
async fn orchestration_native_history_compare_restart_refuses_pending_and_visible_tickets() {
    let mut f = Fixture::new("objective", 2, 1);
    let first = f.review().await;
    f.ask(f.command(&first, "search")).await.unwrap();
    let pending = f.review().await;
    let old_sub = f.subscriber.clone();
    drop(f.host);
    f.host = Arc::new(OrchestrationService::open_persistent(f.root.path(), "g").unwrap());
    f.subscriber = f.host.subscribe("main").unwrap().subscription_id;
    assert_ne!(old_sub, f.subscriber);
    assert!(f.ask(f.command(&first, "check")).await.is_err());
    assert!(f.ask(f.command(&pending, "search")).await.is_err());
    f.host
        .with_store(|s| {
            assert_eq!(
                s.conn
                    .query_row(
                        "SELECT COUNT(*) FROM sqlite_temp_master WHERE name LIKE 'history_group_%'",
                        [],
                        |r| r.get::<_, i64>(0)
                    )
                    .unwrap(),
                0
            );
            let archive = f.root.path().join("portable.db");
            s.backup_to_path(&archive).unwrap();
            let copy = rusqlite::Connection::open(archive).unwrap();
            for table in ["history_indexes", "history_documents", "history_postings"] {
                assert_eq!(
                    copy.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r
                        .get::<_, i64>(0))
                        .unwrap(),
                    0
                );
            }
            Ok(())
        })
        .unwrap();
}
