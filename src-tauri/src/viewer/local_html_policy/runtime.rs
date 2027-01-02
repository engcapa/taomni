//! Bootstrap an offline owner after normal startup or restore. Read just
//! the Core profile row. Never fall through to a Browser identity or assume
//! that an absent row authorizes migration while other writers are active.
use super::{local_access, read};
use crate::viewer::local_html::owner::Owner;
use rusqlite::Connection;

pub(crate) fn offline_owner(generation: &str, db: &Connection) -> Owner {
    let owner = Owner::for_profile(generation);
    if let Err(reason) = bind_committed(db, &owner) {
        // A brand-new owner already denies scripts. Keep the preview usable
        // in that mode even if a restored preference table is unreadable.
        tracing::warn!(reason, "Offline preview retained its safe startup settings");
    }
    owner
}

fn bind_committed(db: &Connection, owner: &Owner) -> Result<(), &'static str> {
    // Keep the schema checks and singleton read in the same SQLite snapshot.
    // Release it before entering the viewer lifecycle lock.
    let tx = db.unchecked_transaction().map_err(|_| "policy-read")?;
    let saved = read(&tx).map_err(|_| "policy-read")?;
    let local = local_access::initial(&tx).map_err(|_| "policy-read")?;
    tx.commit().map_err(|_| "policy-read")?;
    if let Some(policy) = saved {
        // Legacy migration evidence does not grant any current permission.
        owner
            .apply_offline_revision(policy.revision)
            .map_err(|_| "policy-owner")?;
    }
    owner
        .apply_local_access(local.revision, local.access)
        .map_err(|_| "policy-owner")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewer::{
        local_html::{
            LocalSource,
            owner::{Opened, Selection},
            protocol::serve_async,
        },
        local_html_policy::{Link, Status, init_schema},
    };
    use std::fs;
    use tauri::http::Request;

    fn session() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        init_schema(&db).unwrap();
        db.execute_batch(
            "CREATE TABLE browser_preferences(id INTEGER PRIMARY KEY, local_html TEXT);
             INSERT INTO browser_preferences VALUES(1,'legacy data remains opaque');",
        )
        .unwrap();
        db
    }

    #[test]
    fn bootstrap_does_not_initialize_a_missing_or_damaged_core_row() {
        let db = session();
        let old_total = db.total_changes();
        let owner = offline_owner("empty-profile", &db);
        assert_eq!(read(&db).unwrap(), None);
        assert_eq!(db.total_changes(), old_total);
        assert!(owner.attach("main").is_ok());

        db.execute_batch(
            "DROP TABLE core_document_preferences;
                          CREATE TABLE core_document_preferences(scripts);
                          INSERT INTO core_document_preferences VALUES(1);",
        )
        .unwrap();
        let changes = db.total_changes();
        let repaired = offline_owner("unreadable-profile", &db);
        assert_eq!(bind_committed(&db, &repaired), Err("policy-read"));
        assert_eq!(db.total_changes(), changes);
        assert!(repaired.attach("main").is_ok());
        assert!(read(&db).is_err());
    }

    #[tokio::test]
    async fn restored_preference_advances_the_owner_revision_without_executing_scripts() {
        let db = session();
        db.execute_batch(
            "INSERT INTO core_document_preferences VALUES(1,1,19,1,'plugin','migrated',0);",
        )
        .unwrap();
        let before = read(&db).unwrap().unwrap();
        assert_eq!(
            (before.migration, before.link, before.scripts),
            (Status::Migrated, Link::Plugin, true)
        );
        let owner = offline_owner("restored-profile", &db);
        assert!(owner.apply_offline_revision(18).is_err());
        assert_eq!(owner.apply_offline_revision(19).unwrap(), 0);
        let main = owner.attach("main").unwrap();
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("report.html");
        fs::write(
            &file,
            "<p>retained content</p><script>authorScript()</script>",
        )
        .unwrap();
        let grant = owner
            .grant(
                &main,
                Selection {
                    path: file.to_str().unwrap(),
                    source: LocalSource::Local,
                    read_only_reason: None,
                    request_id: "first",
                },
            )
            .unwrap();
        let Opened::Opened { preview } = owner.open(&main, &grant.grant_id, "first").unwrap()
        else {
            panic!("preview must be available with a restored preference")
        };
        let next = owner
            .reload(&main, &preview.id, preview.generation)
            .unwrap();
        assert!(!preview.allow_scripts && !next.allow_scripts);
        let request = Request::builder().uri(next.url).body(Vec::new()).unwrap();
        let response = serve_async(
            request,
            Some(main.label),
            crate::viewer::local_html::owner::lookup,
        )
        .await;
        let body = String::from_utf8(response.into_body()).unwrap();
        assert!(body.contains("retained content"));
        assert!(!body.contains("authorScript()"));
        assert_eq!(read(&db).unwrap(), Some(before));
    }
}
