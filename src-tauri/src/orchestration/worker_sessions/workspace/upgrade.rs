//! Extend the closed workspace recipe set without changing any old receipt.
//! Only a matching live operation can create a row, and only a completed
//! read can publish a single exit proof.
use rusqlite::Connection;

pub(in crate::orchestration) fn migrate(conn: &Connection) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute_batch(
        "CREATE TABLE workspace_jobs_v30(
            operation_id TEXT PRIMARY KEY REFERENCES worker_session_receipts(operation_id) ON DELETE CASCADE,
            recipe TEXT NOT NULL CHECK(recipe IN ('python-bytecode','c-object','cpp-object','rust-metadata','python-tests','node-tests',
                'cpp-definition','cpp-references','cpp-rename-preview')),
            exit_code INTEGER CHECK(exit_code IS NULL OR (typeof(exit_code)='integer' AND exit_code BETWEEN 0 AND 255))
        );
        INSERT INTO workspace_jobs_v30 SELECT operation_id,recipe,exit_code FROM workspace_jobs;
        DROP TABLE workspace_jobs;
        ALTER TABLE workspace_jobs_v30 RENAME TO workspace_jobs;
        CREATE TRIGGER guard_workspace_job BEFORE INSERT ON workspace_jobs
         WHEN NEW.exit_code IS NOT NULL
            OR EXISTS(SELECT 1 FROM workspace_jobs prior WHERE prior.operation_id=NEW.operation_id)
            OR NOT EXISTS(
                SELECT 1 FROM worker_session_receipts r WHERE r.operation_id=NEW.operation_id AND r.state='reading'
                AND r.action=CASE
                    WHEN NEW.recipe IN ('python-tests','node-tests') THEN 'workspace.test'
                    WHEN NEW.recipe='cpp-definition' THEN 'lsp.definition'
                    WHEN NEW.recipe='cpp-references' THEN 'lsp.references'
                    WHEN NEW.recipe='cpp-rename-preview' THEN 'lsp.rename'
                    ELSE 'workspace.build' END)
         BEGIN SELECT RAISE(ABORT,'unbound workspace job'); END;
        CREATE TRIGGER seal_workspace_job BEFORE UPDATE ON workspace_jobs
         WHEN OLD.exit_code IS NOT NULL OR NEW.exit_code IS NULL OR OLD.recipe<>NEW.recipe OR OLD.operation_id<>NEW.operation_id
           OR (NEW.recipe IN ('cpp-definition','cpp-references','cpp-rename-preview') AND NEW.exit_code<>0)
           OR NOT EXISTS(SELECT 1 FROM worker_session_receipts WHERE operation_id=NEW.operation_id AND state='ready')
         BEGIN SELECT RAISE(ABORT,'invalid workspace exit'); END;
        PRAGMA user_version=30;"
    ).map_err(|e|format!("schema v30 worktree language services: {e}"))?;
    tx.commit().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r274_v29_preserves_prior_job_receipts_and_binds_language_actions_and_exit_once() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("PRAGMA foreign_keys=ON;
            CREATE TABLE worker_session_receipts(operation_id TEXT PRIMARY KEY,action TEXT,state TEXT);
            CREATE TABLE workspace_jobs(operation_id TEXT PRIMARY KEY,recipe TEXT NOT NULL,exit_code INTEGER);
            INSERT INTO worker_session_receipts VALUES('old','workspace.build','consumed'),('new','lsp.rename','reading');
            INSERT INTO workspace_jobs VALUES('old','cpp-object',2);
            PRAGMA user_version=29;").unwrap();
        migrate(&db).unwrap();
        let count: i64=db.query_row("SELECT count(*) FROM workspace_jobs WHERE operation_id='old' AND recipe='cpp-object' AND exit_code=2",[],|row|row.get(0)).unwrap();
        assert_eq!(count, 1);
        for invalid in ["cpp-object", "cpp-definition", "cpp-references", "cpp-any"] {
            assert!(
                db.execute(
                    "INSERT INTO workspace_jobs VALUES('new',?1,NULL)",
                    [invalid]
                )
                .is_err()
            );
        }
        db.execute(
            "INSERT INTO workspace_jobs VALUES('new','cpp-rename-preview',NULL)",
            [],
        )
        .unwrap();
        let write = |exit: i64| {
            db.execute(
                "UPDATE workspace_jobs SET exit_code=?1 WHERE operation_id='new'",
                [exit],
            )
        };
        assert!(write(0).is_err());
        db.execute(
            "UPDATE worker_session_receipts SET state='ready' WHERE operation_id='new'",
            [],
        )
        .unwrap();
        assert!(write(1).is_err());
        assert_eq!(write(0).unwrap(), 1);
        assert!(write(0).is_err());
        assert!(
            db.execute(
                "INSERT OR REPLACE INTO workspace_jobs VALUES('old','cpp-object',NULL)",
                []
            )
            .is_err()
        );
        assert_eq!(
            db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
                .unwrap(),
            30
        );
    }

    #[test]
    fn r274_v30_rolls_back_if_a_previous_recipe_cannot_be_preserved() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE worker_session_receipts(operation_id TEXT PRIMARY KEY,action TEXT,state TEXT);
            CREATE TABLE workspace_jobs(operation_id TEXT PRIMARY KEY,recipe TEXT NOT NULL,exit_code INTEGER);
            INSERT INTO worker_session_receipts VALUES('old','workspace.build','consumed');
            INSERT INTO workspace_jobs VALUES('old','unrecognized',2);
            PRAGMA user_version=29;").unwrap();
        assert!(migrate(&db).is_err());
        assert_eq!(
            db.query_row("SELECT recipe FROM workspace_jobs", [], |row| row
                .get::<_, String>(0))
                .unwrap(),
            "unrecognized"
        );
        assert_eq!(
            db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
                .unwrap(),
            29
        );
    }
}
