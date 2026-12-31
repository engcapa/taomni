use super::*;
use crate::viewer::local_html_policy::{Link, Status, init_schema, read};
use std::path::{Path, PathBuf};

struct Fixture {
    _dir: tempfile::TempDir,
    paths: ProfilePaths,
    app: Connection,
}

fn preferences(c: &Connection, scripts: bool, link: &str) {
    c.execute_batch(
        "CREATE TABLE browser_preferences(
        id INTEGER PRIMARY KEY, schema_version INTEGER, revision INTEGER,
        link_target TEXT, local_html TEXT, network TEXT
    );",
    )
    .unwrap();
    c.execute(
        "INSERT INTO browser_preferences VALUES(1,1,4,?1,?2,'ignored-proxy')",
        rusqlite::params![
            link,
            format!(r#"{{"scripts":{scripts},"network":{{"passwordRef":"never-import"}}}}"#)
        ],
    )
    .unwrap();
}

fn settings(path: &Path, scripts: bool, link: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let db = Connection::open(path).unwrap();
    preferences(&db, scripts, link);
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let paths = ProfilePaths::isolated(dir.path());
        let app = Connection::open_in_memory().unwrap();
        init_schema(&app).unwrap();
        Self {
            _dir: dir,
            paths,
            app,
        }
    }

    fn directory(&self) -> PathBuf {
        self.paths.data.join(DIRECTORY)
    }

    fn db(&self, id: &str) -> PathBuf {
        self.directory()
            .parent()
            .unwrap()
            .join(id)
            .join("settings.sqlite")
    }

    fn catalog(&self) {
        fs::create_dir_all(self.directory().parent().unwrap()).unwrap();
        fs::write(
            self.directory(),
            br#"{
            "formatVersion":1, "revision":7, "defaultId":"regular-1",
            "identities":[
                {"id":"regular-1","state":"active","isDefault":true},
                {"id":"regular-2","state":"disabled","isDefault":false}
            ],
            "lastRegularId":"regular-2", "cleanupPending":["retired"]
        }"#,
        )
        .unwrap();
    }

    fn initialize(&mut self) -> Result<Policy, InitializeError> {
        initialize_from_profile(&mut self.app, &self.paths, || {
            (Evidence::Missing, Evidence::Missing)
        })
    }

    fn retryable(&mut self) {
        assert!(matches!(
            self.initialize(),
            Err(InitializeError::LegacyUnreadable)
        ));
        assert_eq!(read(&self.app).unwrap(), None);
    }
}

#[test]
fn pre_catalog_reads_the_transaction_row_without_creating_any_browser_files() {
    let mut f = Fixture::new();
    preferences(&f.app, false, "system");
    let p = f.initialize().unwrap();
    assert_eq!(
        (p.scripts, p.link, p.migration),
        (false, Link::System, Status::Migrated)
    );
    assert!(!f.paths.data.join("browser").exists());
    assert!(matches!(
        read_legacy_row(&f.app),
        Evidence::Value(LegacyRow {
            scripts: Some(false),
            ..
        })
    ));
}

#[test]
fn disabled_identity_can_veto_scripts_but_only_the_default_supplies_link_policy() {
    let mut f = Fixture::new();
    preferences(&f.app, true, "internal");
    f.catalog();
    let primary = f.db("regular-1");
    let disabled = f.db("regular-2");
    settings(&primary, true, "system");
    settings(&disabled, false, "internal");
    let originals = [f.directory(), primary, disabled].map(|p| (p.clone(), fs::read(p).unwrap()));
    let p = f.initialize().unwrap();
    assert_eq!(
        (p.scripts, p.link, p.migration),
        (false, Link::System, Status::Conflict)
    );
    for (file, bytes) in originals {
        assert_eq!(fs::read(&file).unwrap(), bytes);
        for suffix in ["-shm", "-wal", "-journal"] {
            assert!(
                !file
                    .with_file_name(format!("settings.sqlite{suffix}"))
                    .exists()
            );
        }
    }
    assert_eq!(
        f.app
            .query_row("SELECT count(*) FROM core_document_preferences", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap(),
        1
    );
}

#[test]
fn missing_identity_is_not_initialized_and_unlisted_databases_never_influence_policy() {
    let mut f = Fixture::new();
    f.catalog();
    settings(&f.db("regular-1"), true, "internal");
    for path in [
        f.db("retired"),
        f.db("unlisted"),
        f.paths
            .data
            .join("browser/private-sessions/private/settings.sqlite"),
        f.paths
            .data
            .join("browser/remote-sessions/desktop/settings.sqlite"),
    ] {
        settings(&path, false, "system");
    }
    let p = f.initialize().unwrap();
    assert_eq!(
        (p.scripts, p.link, p.migration),
        (true, Link::Ask, Status::Migrated)
    );
    assert!(!f.db("regular-2").parent().unwrap().exists());
    fs::remove_file(f.directory()).unwrap();
    fs::create_dir(f.directory()).unwrap();
    assert_eq!(
        initialize_from_profile(&mut f.app, &f.paths, || panic!("no legacy access")).unwrap(),
        p
    );
}

#[test]
fn any_sidecar_blocks_commit_until_a_stable_snapshot_can_be_acquired() {
    let mut f = Fixture::new();
    f.catalog();
    let path = f.db("regular-1");
    settings(&path, true, "system");
    for suffix in ["-wal", "-shm", "-journal"] {
        let sidecar = path.with_file_name(format!("settings.sqlite{suffix}"));
        fs::write(&sidecar, b"unmerged changes").unwrap();
        f.retryable();
        assert_eq!(fs::read(&sidecar).unwrap(), b"unmerged changes");
        fs::remove_file(sidecar).unwrap();
    }
    assert!(f.initialize().unwrap().scripts);
}

#[test]
fn hard_linked_files_and_non_regular_catalog_cannot_authorize_app_fallback() {
    let mut f = Fixture::new();
    preferences(&f.app, true, "system");
    fs::create_dir_all(f.directory()).unwrap();
    f.retryable();
    fs::remove_dir(f.directory()).unwrap();
    f.catalog();
    let path = f.db("regular-1");
    settings(&path, true, "system");
    let alias = f.paths.data.join("foreign.sqlite");
    fs::hard_link(&path, &alias).unwrap();
    f.retryable();
    fs::remove_file(alias).unwrap();
    assert!(f.initialize().unwrap().scripts);
}

#[test]
fn identity_and_sidecar_changes_between_reads_abort_the_snapshot() {
    for change in ["catalog", "row", "sidecar", "new-row"] {
        let f = Fixture::new();
        f.catalog();
        let primary = f.db("regular-1");
        settings(&primary, true, "system");
        let result = Snapshot::start(&f.paths)
            .unwrap()
            .collect(&f.app, || match change {
                "catalog" => fs::write(f.directory(), b"{}").unwrap(),
                "row" => {
                    Connection::open(&primary)
                        .unwrap()
                        .execute("UPDATE browser_preferences SET revision=5", [])
                        .unwrap();
                }
                "sidecar" => {
                    fs::write(primary.with_file_name("settings.sqlite-wal"), b"x").unwrap()
                }
                _ => settings(&f.db("regular-2"), false, "internal"),
            });
        assert!(result.is_err(), "{change} must invalidate the snapshot");
    }
}

#[test]
fn invalid_catalog_and_invalid_database_never_inherit_enabled_scripts() {
    for invalid_catalog in [true, false] {
        let mut f = Fixture::new();
        preferences(&f.app, true, "system");
        f.catalog();
        if invalid_catalog {
            fs::write(f.directory(), b"bad directory").unwrap();
        } else {
            let db = f.db("regular-1");
            fs::create_dir_all(db.parent().unwrap()).unwrap();
            fs::write(db, b"not a database").unwrap();
        }
        let p = initialize_from_profile(&mut f.app, &f.paths, || {
            (Evidence::Missing, Evidence::Value(true))
        })
        .unwrap();
        assert_eq!(
            (p.scripts, p.link, p.migration),
            (false, Link::Ask, Status::Invalid)
        );
    }
}

#[test]
fn partition_roots_and_oversized_sources_remain_retryable() {
    let mut f = Fixture::new();
    f.paths.browser_partition = Some(f.paths.data.join("browser/remote-sessions/desktop"));
    f.retryable();
    f.paths.browser_partition = None;
    f.catalog();
    let db = f.db("regular-1");
    fs::create_dir_all(db.parent().unwrap()).unwrap();
    fs::File::create(&db)
        .unwrap()
        .set_len(MAX_DATABASE + 1)
        .unwrap();
    f.retryable();
    fs::remove_file(&db).unwrap();
    settings(&db, true, "internal");
    assert!(f.initialize().unwrap().scripts);
}

#[test]
fn shadow_tables_and_malformed_singletons_cannot_supply_an_opt_in() {
    let f = Fixture::new();
    preferences(&f.app, false, "system");
    f.app
        .execute_batch(
            r#"CREATE TEMP TABLE browser_preferences AS
        SELECT 1 AS id, 1 AS schema_version, 4 AS revision, 'internal' AS link_target,
        '{"scripts":true}' AS local_html;"#,
        )
        .unwrap();
    assert!(matches!(
        read_legacy_row(&f.app),
        Evidence::Value(LegacyRow {
            scripts: Some(false),
            link: Some(Link::System),
            ..
        })
    ));
    f.app
        .execute_batch(
            "DROP TABLE temp.browser_preferences;
        INSERT INTO main.browser_preferences SELECT 2,1,5,'internal','{}','';",
        )
        .unwrap();
    assert_eq!(read_legacy_row(&f.app), Evidence::Invalid);
    f.app.execute_batch(r#"DROP TABLE main.browser_preferences;
        CREATE TABLE browser_preferences(id INTEGER, schema_version INTEGER, revision INTEGER, link_target TEXT, local_html TEXT);
        INSERT INTO browser_preferences VALUES(1,1,4,'internal','{"scripts":true}'),(1,1,5,'internal','{"scripts":false}');"#).unwrap();
    assert_eq!(read_legacy_row(&f.app), Evidence::Invalid);
}

#[test]
fn rollback_journal_is_required_for_deserializing_a_standalone_database() {
    let f = Fixture::new();
    let db = f.db("regular-1");
    settings(&db, true, "system");
    let mut image = fs::read(db).unwrap();
    assert!(matches!(
        scalar(&image),
        Evidence::Value(LegacyRow {
            scripts: Some(true),
            ..
        })
    ));
    image[18..20].copy_from_slice(&[2, 2]);
    assert_eq!(scalar(&image), Evidence::Unreadable);
}
