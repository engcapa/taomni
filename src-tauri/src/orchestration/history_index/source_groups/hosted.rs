use super::*;

#[tokio::test]
#[ignore = "hosted isolated writer restart and archive projection"]
async fn orchestration_native_history_sources_restart_rejects_partial_approvals_and_untrusted_backups()
 {
    for partial in [false, true] {
        let mut f = Mixed::pair();
        let view = if partial {
            f.first().await
        } else {
            f.complete().await
        };
        let before = f.owner.subscriber.clone();
        let root = f.owner.root.path().to_owned();
        drop(f.owner.host);
        f.owner.host = Arc::new(OrchestrationService::open_persistent(&root, "g").unwrap());
        f.owner.subscriber = f.owner.host.subscribe("main").unwrap().subscription_id;
        assert_ne!(before, f.owner.subscriber);
        let late = if partial {
            f.approve(&view)
        } else {
            f.check(&view)
        };
        assert!(f.ask(late).await.is_err());
        assert_eq!(f.ledger().len(), if partial { 0 } else { 2 });
        f.host
            .with_store(|s| {
                assert_eq!(s.conn.query_row(
                "SELECT COUNT(*) FROM sqlite_temp_master WHERE name LIKE 'history_group_%'",
                [],|r|r.get::<_,i64>(0)).unwrap(),0);
                let archive = root.join("portable.db");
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
    println!("source-group-restart partial=denied visible=denied grants=ephemeral archived-fts=0");
}
