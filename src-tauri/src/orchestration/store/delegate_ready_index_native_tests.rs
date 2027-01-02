//! Native persistent-store startup with an existing old DB that predates
//! the additive index. No provider, credential, budget or task is created.
use super::{OrchestrationStore, delegate_ready_index};
use rusqlite::params;

#[test]
fn r2947_ready_lookup_index_reopens_existing_profile_with_malformed_original_events() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("orch.sqlite");
    let version: i64;
    {
        let store = OrchestrationStore::open(&path, "gen").unwrap();
        store
            .conn
            .execute("DROP INDEX delegate_ready_dispatch_origin", [])
            .unwrap();
        version = store
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        for (id, body) in [
            ("old-fixture-malformed", "{".to_owned()),
            (
                "old-fixture-oversized",
                serde_json::json!({"taskId":"target","extra":"x".repeat(70_000)}).to_string(),
            ),
            (
                "old-fixture-active",
                serde_json::json!({"dispatchId":"old-fixture-active","taskId":"other"}).to_string(),
            ),
        ] {
            store.conn.execute("INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at)
                VALUES('gen','fixture',?1,1,'dispatch.active',?2,101)",params![id,body]).unwrap();
        }
    }
    let reopened = OrchestrationStore::open(&path, "gen").unwrap();
    assert_eq!(
        reopened
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        version
    );
    assert_eq!(reopened.conn.query_row("SELECT count(*) FROM sqlite_master WHERE type='index' AND name='delegate_ready_dispatch_origin'",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    assert_eq!(
        reopened
            .conn
            .query_row(
                "SELECT count(*) FROM events WHERE entity_id GLOB 'old-fixture-*'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        3
    );
    assert!(!delegate_ready_index::has_dispatch_receipt(&reopened.conn, "gen", "target").unwrap());
    assert!(delegate_ready_index::has_dispatch_receipt(&reopened.conn, "gen", "other").unwrap());
    reopened.conn.execute("INSERT INTO events(generation,run_id,entity_id,revision,event_type,projection_json,created_at)
        VALUES('gen','fixture','old-fixture-new-malformed',1,'dispatch.claimed','{',102)",[]).unwrap();
    assert!(!delegate_ready_index::has_dispatch_receipt(&reopened.conn, "gen", "target").unwrap());
}
