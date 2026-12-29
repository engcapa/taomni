//! Extend the recipe catalogue without treating existing single-file
//! approvals as permission for any additional source file.
use rusqlite::Connection;

pub(in crate::orchestration) fn migrate_projects(db: &Connection) -> Result<(), String> {
    let tx = db.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute_batch(
        "CREATE TABLE workspace_jobs_v32(
            operation_id TEXT PRIMARY KEY REFERENCES worker_session_receipts(operation_id) ON DELETE CASCADE,
            recipe TEXT NOT NULL CHECK(recipe IN ('python-bytecode','c-object','cpp-object','rust-metadata','python-tests','node-tests',
                'cpp-definition','cpp-references','cpp-rename-preview','python-modules','python-suite','node-suite',
                'rust-modules','c-headers','cpp-headers')),
            exit_code INTEGER CHECK(exit_code IS NULL OR (typeof(exit_code)='integer' AND exit_code BETWEEN 0 AND 255))
        );
        INSERT INTO workspace_jobs_v32 SELECT operation_id,recipe,exit_code FROM workspace_jobs;
        DROP TABLE workspace_jobs;
        ALTER TABLE workspace_jobs_v32 RENAME TO workspace_jobs;
        CREATE TRIGGER guard_workspace_job BEFORE INSERT ON workspace_jobs
         WHEN NEW.exit_code IS NOT NULL
            OR EXISTS(SELECT 1 FROM workspace_jobs prior WHERE prior.operation_id=NEW.operation_id)
            OR NOT EXISTS(
                SELECT 1 FROM worker_session_receipts r WHERE r.operation_id=NEW.operation_id AND r.state='reading'
                AND r.action=CASE
                    WHEN NEW.recipe IN ('python-tests','node-tests') THEN 'workspace.test'
                    WHEN NEW.recipe IN ('python-suite','node-suite') THEN 'workspace.test_project'
                    WHEN NEW.recipe IN ('python-modules','rust-modules','c-headers','cpp-headers') THEN 'workspace.build_project'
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
        PRAGMA user_version=32;"
    ).map_err(|e|format!("schema v32 reviewed workspace projects: {e}"))?;
    tx.commit().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::worker_sessions::workspace::Recipe::*;

    fn old() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("PRAGMA foreign_keys=ON;
          CREATE TABLE worker_session_receipts(operation_id TEXT PRIMARY KEY,action TEXT,state TEXT);
          CREATE TABLE workspace_jobs(operation_id TEXT PRIMARY KEY,recipe TEXT NOT NULL,exit_code INTEGER);
          INSERT INTO worker_session_receipts VALUES('old','lsp.definition','consumed'),('test','workspace.test_project','reading'),
            ('build','workspace.build_project','reading'),('single','workspace.build','reading'),('symbol','lsp.references','reading');
          INSERT INTO workspace_jobs VALUES('old','cpp-definition',0);
          PRAGMA user_version=31;").unwrap();
        db
    }

    #[test]
    fn r416_upgrade_retains_language_receipts_and_keeps_each_project_in_its_original_scope() {
        for recipe in [
            PythonModules,
            PythonSuite,
            NodeSuite,
            RustModules,
            CHeaders,
            CppHeaders,
        ] {
            let db = old();
            migrate_projects(&db).unwrap();
            assert_eq!(db.query_row("SELECT count(*) FROM workspace_jobs WHERE recipe='cpp-definition' AND exit_code=0",[],|r|r.get::<_,u32>(0)).unwrap(),1);
            let operation = if recipe.scope().action() == "workspace.test_project" {
                "test"
            } else {
                "build"
            };
            for id in ["symbol", "test", "build", "other", "old", "single"] {
                let result = db.execute(
                    "INSERT OR REPLACE INTO workspace_jobs VALUES(?1,?2,NULL)",
                    [id, recipe.id()],
                );
                assert_eq!(result.is_ok(), operation == id);
            }
            assert!(
                db.execute(
                    "INSERT OR REPLACE INTO workspace_jobs VALUES(?1,?2,NULL)",
                    [operation, recipe.id()]
                )
                .is_err()
            );
            assert!(
                db.execute(
                    "UPDATE workspace_jobs SET exit_code=0 WHERE operation_id=?1",
                    [operation]
                )
                .is_err()
            );
            db.execute(
                "UPDATE worker_session_receipts SET state='ready' WHERE operation_id=?1",
                [operation],
            )
            .unwrap();
            db.execute(
                "UPDATE workspace_jobs SET exit_code=3 WHERE operation_id=?1",
                [operation],
            )
            .unwrap();
            assert!(
                db.execute(
                    "UPDATE workspace_jobs SET exit_code=0 WHERE operation_id=?1",
                    [operation]
                )
                .is_err()
            );
        }
    }

    #[test]
    fn r416_unknown_recipe_aborts_upgrade_and_keeps_the_previous_workspace_receipt() {
        let db = old();
        db.execute("UPDATE workspace_jobs SET recipe='unknown'", [])
            .unwrap();
        assert!(migrate_projects(&db).is_err());
        assert_eq!(
            db.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
                .unwrap(),
            31
        );
        assert_eq!(
            db.query_row("SELECT recipe FROM workspace_jobs", [], |r| r
                .get::<_, String>(0))
                .unwrap(),
            "unknown"
        );
    }
}
