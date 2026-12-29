//! Invalidation changes a small ordinary row in the source transaction.
//! Never run virtual-table statements from a trigger. Old postings are
//! unreachable immediately and are discarded on refresh or the next open.
use super::*;
use rusqlite::Connection;

const CREATE: &str = r#"
CREATE TABLE IF NOT EXISTS history_indexes (
    run_id TEXT NOT NULL,
    source TEXT NOT NULL CHECK(source IN ('objective','tasks','events','sessions')),
    generation TEXT NOT NULL,
    index_ref TEXT NOT NULL UNIQUE,
    revision INTEGER NOT NULL CHECK(revision>0),
    state TEXT NOT NULL CHECK(state IN ('partial','ready','limited','stale')),
    position TEXT NOT NULL,
    indexed INTEGER NOT NULL CHECK(indexed>=0),
    excluded INTEGER NOT NULL CHECK(excluded>=0),
    terms INTEGER NOT NULL CHECK(terms>=0),
    PRIMARY KEY(run_id,source)
);
CREATE TABLE IF NOT EXISTS history_documents(
    id INTEGER PRIMARY KEY,
    index_ref TEXT NOT NULL REFERENCES history_indexes(index_ref),
    entity TEXT NOT NULL,
    UNIQUE(index_ref,entity)
);
CREATE VIRTUAL TABLE IF NOT EXISTS history_postings USING fts5(terms,tokenize='ascii');
INSERT INTO history_postings(history_postings,rank) VALUES('secure-delete',1);
CREATE INDEX IF NOT EXISTS history_run_tasks ON tasks(run_id,id);
CREATE INDEX IF NOT EXISTS history_run_events ON events(run_id,seq);
CREATE INDEX IF NOT EXISTS history_dispatch_sessions ON sessions(dispatch_id,id);
CREATE TRIGGER IF NOT EXISTS history_run_title AFTER UPDATE OF objective ON runs
    WHEN OLD.objective IS NOT NEW.objective
    BEGIN UPDATE history_indexes SET state='stale',revision=revision+1
       WHERE run_id=OLD.id AND source='objective' AND state<>'stale'; END;
CREATE TRIGGER IF NOT EXISTS history_run_owner AFTER UPDATE OF id,coordinator_principal ON runs
    BEGIN UPDATE history_indexes SET state='stale',revision=revision+1 WHERE run_id IN (OLD.id,NEW.id) AND state<>'stale'; END;
CREATE TRIGGER IF NOT EXISTS history_run_replaced AFTER INSERT ON runs
    BEGIN UPDATE history_indexes SET state='stale',revision=revision+1 WHERE run_id=NEW.id AND state<>'stale'; END;
CREATE TRIGGER IF NOT EXISTS history_run_gone BEFORE DELETE ON runs
    BEGIN UPDATE history_indexes SET state='stale',revision=revision+1 WHERE run_id=OLD.id AND state<>'stale'; END;
CREATE TRIGGER IF NOT EXISTS history_dispatch_moved BEFORE UPDATE OF id,task_id ON dispatches
    BEGIN UPDATE history_indexes SET state='stale',revision=revision+1
       WHERE run_id IN (SELECT run_id FROM tasks WHERE id IN (OLD.task_id,NEW.task_id))
         AND source='sessions' AND state<>'stale'; END;
CREATE TRIGGER IF NOT EXISTS history_dispatch_gone BEFORE DELETE ON dispatches
    BEGIN UPDATE history_indexes SET state='stale',revision=revision+1
       WHERE run_id IN (SELECT run_id FROM tasks WHERE id=OLD.task_id) AND source='sessions' AND state<>'stale'; END;
CREATE TRIGGER IF NOT EXISTS history_task_moved BEFORE UPDATE OF id,run_id ON tasks
    BEGIN UPDATE history_indexes SET state='stale',revision=revision+1
       WHERE run_id IN (OLD.run_id,NEW.run_id) AND source='sessions' AND state<>'stale'; END;
CREATE TRIGGER IF NOT EXISTS history_old_task BEFORE INSERT ON tasks
    BEGIN UPDATE history_indexes SET state='stale',revision=revision+1
       WHERE run_id IN (SELECT run_id FROM tasks WHERE id=NEW.id)
         AND source IN ('tasks','sessions') AND state<>'stale'; END;
CREATE TRIGGER IF NOT EXISTS history_old_event BEFORE INSERT ON events WHEN NEW.seq>=0
    BEGIN UPDATE history_indexes SET state='stale',revision=revision+1
       WHERE run_id IN (SELECT run_id FROM events WHERE seq=NEW.seq)
         AND source='events' AND state<>'stale'; END;
CREATE TRIGGER IF NOT EXISTS history_old_dispatch BEFORE INSERT ON dispatches
    BEGIN UPDATE history_indexes SET state='stale',revision=revision+1
       WHERE run_id IN (SELECT t.run_id FROM tasks t JOIN dispatches d ON d.task_id=t.id WHERE d.id=NEW.id)
         AND source='sessions' AND state<>'stale'; END;
CREATE TRIGGER IF NOT EXISTS history_old_session BEFORE INSERT ON sessions
    BEGIN UPDATE history_indexes SET state='stale',revision=revision+1
       WHERE run_id IN (SELECT t.run_id FROM tasks t JOIN dispatches d ON d.task_id=t.id
         JOIN sessions s ON s.dispatch_id=d.id WHERE s.id=NEW.id AND
          (s.dispatch_id<>NEW.dispatch_id OR s.provider<>NEW.provider OR s.version<>NEW.version))
         AND source='sessions' AND state<>'stale'; END;
CREATE TRIGGER IF NOT EXISTS history_task_gone BEFORE DELETE ON tasks
    BEGIN UPDATE history_indexes SET state='stale',revision=revision+1
       WHERE run_id=OLD.run_id AND source='sessions' AND state<>'stale'; END;
"#;

pub(in crate::orchestration) fn migrate(conn: &Connection) -> std::result::Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute_batch(CREATE)
        .map_err(|e| format!("schema v28 search indexes: {e}"))?;
    // All identifiers are fixed schema literals. Session ownership is
    // resolved through the physical dispatch, never a label from the UI.
    for (source, fields, reference) in [
        ("tasks", "id,run_id,title,state", "ROW.run_id"),
        ("events", "seq,run_id,event_type", "ROW.run_id"),
        (
            "sessions",
            "id,dispatch_id,provider,version",
            "(SELECT t.run_id FROM dispatches d JOIN tasks t ON t.id=d.task_id WHERE d.id=ROW.dispatch_id)",
        ),
    ] {
        let old = reference.replace("ROW.", "OLD.");
        let new = reference.replace("ROW.", "NEW.");
        for (name, event, selector) in [
            ("add", "AFTER INSERT".into(), format!("run_id={new}")),
            (
                "edit",
                format!("AFTER UPDATE OF {fields}"),
                format!("run_id IN ({old},{new})"),
            ),
            ("remove", "BEFORE DELETE".into(), format!("run_id={old}")),
        ] {
            tx.execute_batch(&format!(
                "CREATE TRIGGER IF NOT EXISTS history_{source}_{name} {event} ON {source}
                 BEGIN UPDATE history_indexes SET state='stale',revision=revision+1
                     WHERE source='{source}' AND state<>'stale' AND {selector}; END;"
            ))
            .map_err(|e| format!("schema v28 invalidate {source}: {e}"))?;
        }
    }
    tx.execute_batch("PRAGMA user_version=28")
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

pub(super) fn erase(conn: &Connection, id: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM history_postings WHERE rowid IN (SELECT id FROM history_documents WHERE index_ref=?1)",[id]
    ).map_err(|_|unavailable())?;
    conn.execute("DELETE FROM history_documents WHERE index_ref=?1", [id])
        .map_err(|_| unavailable())?;
    if conn
        .execute("DELETE FROM history_indexes WHERE index_ref=?1", [id])
        .map_err(|_| unavailable())?
        != 1
    {
        return Err(changed());
    }
    Ok(())
}

/// The archive transition makes Run Tools unavailable. Drop the derived
/// index in the same writer transaction so it cannot outlive the review UI.
pub(in crate::orchestration) fn forget_run(store: &OrchestrationStore, run: &str) -> Result<()> {
    for source in SOURCES {
        if let Some(row) = Index::load(store, run, source)? {
            erase(&store.conn, &row.binding.index_ref)?;
            row.audit(store, "archived")?;
        }
    }
    Ok(())
}

pub(in crate::orchestration) fn recover(store: &OrchestrationStore) -> Result<()> {
    let stale:Vec<String>=store.conn.prepare(
        "SELECT index_ref FROM history_indexes i WHERE generation<>?1 OR state='stale'
        OR NOT EXISTS(SELECT 1 FROM runs r WHERE r.id=i.run_id AND coordinator_principal='desktop-human'
                 AND r.state IN ('active','settled'))"
    ).and_then(|mut s|s.query_map([store.generation()],|r|r.get(0))?.collect()).map_err(|_|unavailable())?;
    for id in stale {
        erase(&store.conn, &id)?
    }
    Ok(())
}

pub(in crate::orchestration) fn scrub(conn: &Connection) -> rusqlite::Result<()> {
    if conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? >= 28 {
        conn.execute_batch("DELETE FROM history_postings; DELETE FROM history_documents; DELETE FROM history_indexes;")?;
    }
    Ok(())
}
