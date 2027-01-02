//! Core-owned document policies, independent of legacy Browser runtime.
//! An exclusive startup can commit verified evidence from a prior run.
//! Only the profile owner can inspect the read-only legacy source.
pub(crate) mod ipc;
pub(crate) mod legacy_catalog;
pub(crate) mod legacy_source;
pub(crate) mod link_choice;
mod local_access;
pub(crate) mod maintenance;
#[cfg(test)]
mod profile_tests;
mod runtime;
mod scalar;
mod script_choice;
mod storage;
pub(crate) mod transition;
pub(crate) use runtime::offline_owner;
pub(crate) use scalar::read_legacy_row;
pub(crate) use storage::{
    InitializeError, WriteOutcome, init_schema, initialize_once, read, write,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Evidence<T> {
    Missing,
    Value(T),
    Invalid,
    Unreadable,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Link {
    Ask,
    System,
    Plugin,
}
impl Link {
    fn as_str(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::System => "system",
            Self::Plugin => "plugin",
        }
    }
    fn parse(s: &str) -> Option<Self> {
        match s {
            "ask" => Some(Self::Ask),
            "system" => Some(Self::System),
            "plugin" => Some(Self::Plugin),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LegacyRow {
    pub revision: u64,
    pub scripts: Option<bool>,
    pub link: Option<Link>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct IdentityRow {
    pub id: String,
    pub row: Evidence<LegacyRow>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LegacyRows {
    NoCatalog(Evidence<LegacyRow>),
    Ordinary {
        default_id: String,
        default_active: bool,
        rows: Vec<IdentityRow>,
    },
    Invalid,
    Unreadable,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Marker {
    None,
    Failed,
    Committed {
        owner: Option<String>,
        revision: u64,
        scripts_invalid: bool,
    },
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LegacyInput {
    pub rows: LegacyRows,
    pub marker: Evidence<Marker>,
    pub file_open_scripts: Evidence<bool>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    Migrated,
    NoSource,
    Conflict,
    Invalid,
    Unreadable,
}
impl Status {
    fn as_str(self) -> &'static str {
        match self {
            Self::Migrated => "migrated",
            Self::NoSource => "no-source",
            Self::Conflict => "conflict",
            Self::Invalid => "invalid",
            Self::Unreadable => "unreadable",
        }
    }
    fn parse(s: &str) -> Option<Self> {
        match s {
            "migrated" => Some(Self::Migrated),
            "no-source" => Some(Self::NoSource),
            "conflict" => Some(Self::Conflict),
            "invalid" => Some(Self::Invalid),
            "unreadable" => Some(Self::Unreadable),
            _ => None,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Policy {
    pub revision: u64,
    pub scripts: bool,
    pub link: Link,
    pub migration: Status,
    pub link_warning: bool,
}

fn inspect_row(row: &Evidence<LegacyRow>) -> std::result::Result<(), Status> {
    match row {
        Evidence::Unreadable => Err(Status::Unreadable),
        Evidence::Invalid | Evidence::Value(LegacyRow { scripts: None, .. }) => {
            Err(Status::Invalid)
        }
        _ => Ok(()),
    }
}
fn observed(row: &Evidence<LegacyRow>) -> Option<&LegacyRow> {
    match row {
        Evidence::Value(row) => Some(row),
        _ => None,
    }
}
fn default_policy(status: Status) -> Policy {
    Policy {
        revision: 1,
        scripts: false,
        link: Link::Ask,
        migration: status,
        link_warning: matches!(status, Status::Invalid | Status::Unreadable),
    }
}
fn choose_db(row: &Evidence<LegacyRow>) -> Option<bool> {
    // Old schema eagerly initialized a revision-0 scripts=true row; that
    // alone is not evidence of user opt-in. Preserve false at revision 0.
    observed(row).and_then(|r| r.scripts.filter(|v| !*v || r.revision > 0))
}
fn safe_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// Resolve strictly from scalar observations. The default ordinary identity
/// owns link choice; neither last-used identity nor stale renderer storage
/// replaces it. Invalid or conflicting scripts cannot become enabled.
pub(crate) fn resolve_legacy(input: &LegacyInput) -> Policy {
    let (default, observed_rows): (&Evidence<LegacyRow>, Vec<&Evidence<LegacyRow>>) =
        match &input.rows {
            LegacyRows::Invalid => return default_policy(Status::Invalid),
            LegacyRows::Unreadable => return default_policy(Status::Unreadable),
            LegacyRows::NoCatalog(row) => (row, vec![row]),
            LegacyRows::Ordinary {
                default_id,
                default_active,
                rows,
            } => {
                let mut ids = std::collections::HashSet::new();
                if !default_active
                    || !safe_id(default_id)
                    || rows
                        .iter()
                        .any(|r| !safe_id(&r.id) || !ids.insert(r.id.as_str()))
                {
                    return default_policy(Status::Invalid);
                }
                let Some(default) = rows.iter().find(|r| &r.id == default_id) else {
                    return default_policy(Status::Invalid);
                };
                (&default.row, rows.iter().map(|r| &r.row).collect())
            }
        };
    let file_key_needed = matches!(
        &input.marker,
        Evidence::Missing | Evidence::Value(Marker::None | Marker::Failed)
    );
    if observed_rows
        .iter()
        .any(|r| matches!(r, Evidence::Unreadable))
        || matches!(&input.marker, Evidence::Unreadable)
        || (file_key_needed && matches!(&input.file_open_scripts, Evidence::Unreadable))
    {
        return default_policy(Status::Unreadable);
    }
    let (link, link_warning) = match default {
        Evidence::Missing => (Link::Ask, false),
        Evidence::Value(row) => match row.link {
            Some(Link::Ask) => (Link::Ask, false),
            Some(Link::System) => (Link::System, false),
            _ => (Link::Ask, true),
        },
        _ => (Link::Ask, true),
    };
    let finish = |scripts, migration| {
        if migration == Status::Unreadable {
            default_policy(Status::Unreadable)
        } else {
            Policy {
                revision: 1,
                scripts,
                link,
                migration,
                link_warning,
            }
        }
    };
    for row in &observed_rows {
        if let Err(status) = inspect_row(row) {
            return finish(false, status);
        }
    }
    let candidate = match &input.marker {
        Evidence::Invalid => return finish(false, Status::Invalid),
        Evidence::Unreadable => return finish(false, Status::Unreadable),
        Evidence::Value(Marker::Committed {
            owner,
            revision,
            scripts_invalid,
        }) => {
            if *scripts_invalid || *revision == 0 {
                return finish(false, Status::Invalid);
            }
            let owner_row = match &input.rows {
                LegacyRows::Ordinary { rows, .. } => match owner {
                    Some(owner) => rows.iter().find(|r| &r.id == owner).map(|r| &r.row),
                    None if rows.len() == 1 => Some(&rows[0].row),
                    None => None,
                },
                LegacyRows::NoCatalog(row) if owner.is_none() => Some(row),
                _ => None,
            }
            .and_then(observed);
            if owner_row.is_none_or(|r| r.revision < *revision) || observed(default).is_none() {
                return finish(false, Status::Invalid);
            }
            // A committed migration takes precedence; never inspect stale key.
            choose_db(default)
        }
        Evidence::Value(Marker::None) => match &input.file_open_scripts {
            Evidence::Missing => choose_db(default),
            Evidence::Unreadable => return finish(false, Status::Unreadable),
            Evidence::Invalid => return finish(false, Status::Invalid),
            Evidence::Value(_) => return finish(false, Status::Conflict),
        },
        Evidence::Missing | Evidence::Value(Marker::Failed) => match &input.file_open_scripts {
            Evidence::Value(v) => Some(*v),
            Evidence::Missing => choose_db(default),
            Evidence::Invalid => return finish(false, Status::Invalid),
            Evidence::Unreadable => return finish(false, Status::Unreadable),
        },
    };
    let mut seen_true = candidate == Some(true);
    let mut seen_false = candidate == Some(false);
    for row in observed_rows.into_iter().filter_map(choose_db) {
        seen_true |= row;
        seen_false |= !row;
    }
    if seen_true && seen_false {
        return finish(false, Status::Conflict);
    }
    match candidate {
        Some(v) => finish(v, Status::Migrated),
        None => finish(false, Status::NoSource),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::{Connection, Result, params};
    fn row(revision: u64, scripts: bool, link: Link) -> Evidence<LegacyRow> {
        Evidence::Value(LegacyRow {
            revision,
            scripts: Some(scripts),
            link: Some(link),
        })
    }
    fn legacy(
        row: Evidence<LegacyRow>,
        marker: Evidence<Marker>,
        file_open_scripts: Evidence<bool>,
    ) -> LegacyInput {
        LegacyInput {
            rows: LegacyRows::NoCatalog(row),
            marker,
            file_open_scripts,
        }
    }
    fn committed(owner: Option<&str>, revision: u64) -> Evidence<Marker> {
        Evidence::Value(Marker::Committed {
            owner: owner.map(str::to_owned),
            revision,
            scripts_invalid: false,
        })
    }
    fn ordinary(
        default: Evidence<LegacyRow>,
        other: Evidence<LegacyRow>,
        marker: Evidence<Marker>,
        file_open_scripts: Evidence<bool>,
    ) -> LegacyInput {
        LegacyInput {
            rows: LegacyRows::Ordinary {
                default_id: "default".into(),
                default_active: true,
                rows: vec![
                    IdentityRow {
                        id: "default".into(),
                        row: default,
                    },
                    IdentityRow {
                        id: "other".into(),
                        row: other,
                    },
                ],
            },
            marker,
            file_open_scripts,
        }
    }
    #[test]
    fn committed_marker_ignores_rollback_key_but_requires_current_owner_revision() {
        let p = resolve_legacy(&legacy(
            row(3, false, Link::System),
            committed(None, 2),
            Evidence::Value(true),
        ));
        assert_eq!(
            (p.scripts, p.link, p.migration),
            (false, Link::System, Status::Migrated)
        );
        let p = resolve_legacy(&legacy(
            row(3, true, Link::System),
            committed(None, 2),
            Evidence::Unreadable,
        ));
        assert!(p.scripts);
        let p = resolve_legacy(&legacy(
            row(3, true, Link::System),
            committed(None, 4),
            Evidence::Value(true),
        ));
        assert_eq!((p.scripts, p.migration), (false, Status::Invalid));
    }
    #[test]
    fn default_ordinary_row_owns_links_and_any_explicit_script_conflict_denies() {
        let p = resolve_legacy(&ordinary(
            row(2, true, Link::Ask),
            row(3, true, Link::System),
            committed(Some("default"), 2),
            Evidence::Missing,
        ));
        assert_eq!(
            (p.scripts, p.link, p.migration),
            (true, Link::Ask, Status::Migrated)
        );
        let p = resolve_legacy(&ordinary(
            row(2, true, Link::System),
            row(3, false, Link::Ask),
            committed(Some("default"), 2),
            Evidence::Missing,
        ));
        assert_eq!(
            (p.scripts, p.link, p.migration),
            (false, Link::System, Status::Conflict)
        );
        let p = resolve_legacy(&ordinary(
            row(2, true, Link::System),
            row(3, true, Link::Ask),
            committed(Some("missing"), 2),
            Evidence::Missing,
        ));
        assert_eq!((p.scripts, p.migration), (false, Status::Invalid));
    }
    #[test]
    fn unreadable_or_invalid_sources_never_enable_and_synthesized_defaults_do_not_authorize() {
        let synthesized = row(0, true, Link::Ask);
        assert!(
            !resolve_legacy(&legacy(
                synthesized.clone(),
                Evidence::Missing,
                Evidence::Missing
            ))
            .scripts
        );
        assert!(
            !resolve_legacy(&legacy(
                synthesized.clone(),
                Evidence::Missing,
                Evidence::Value(false)
            ))
            .scripts
        );
        assert!(
            resolve_legacy(&legacy(
                synthesized.clone(),
                Evidence::Missing,
                Evidence::Value(true)
            ))
            .scripts
        );
        assert_eq!(
            resolve_legacy(&legacy(
                synthesized,
                Evidence::Missing,
                Evidence::Unreadable
            ))
            .migration,
            Status::Unreadable
        );
        let p = resolve_legacy(&legacy(
            row(3, true, Link::Ask),
            Evidence::Value(Marker::None),
            Evidence::Missing,
        ));
        assert!(p.scripts);
        let p = resolve_legacy(&legacy(
            row(3, false, Link::Ask),
            Evidence::Value(Marker::Failed),
            Evidence::Value(true),
        ));
        assert_eq!((p.scripts, p.migration), (false, Status::Conflict));
        let p = resolve_legacy(&LegacyInput {
            rows: LegacyRows::Invalid,
            marker: Evidence::Missing,
            file_open_scripts: Evidence::Value(true),
        });
        assert_eq!(
            (p.scripts, p.link, p.migration),
            (false, Link::Ask, Status::Invalid)
        );
    }
    #[test]
    fn disabled_default_and_partial_invalid_marker_fail_closed() {
        let mut input = ordinary(
            row(2, true, Link::System),
            row(3, true, Link::Ask),
            Evidence::Missing,
            Evidence::Value(true),
        );
        if let LegacyRows::Ordinary { default_active, .. } = &mut input.rows {
            *default_active = false;
        }
        let p = resolve_legacy(&input);
        assert_eq!(
            (p.scripts, p.link, p.migration),
            (false, Link::Ask, Status::Invalid)
        );
        let marker = Evidence::Value(Marker::Committed {
            owner: None,
            revision: 1,
            scripts_invalid: true,
        });
        assert_eq!(
            resolve_legacy(&legacy(
                row(3, true, Link::Ask),
                marker,
                Evidence::Value(true)
            ))
            .migration,
            Status::Invalid
        );
    }
    fn create_old(conn: &Connection) -> Result<()> {
        conn.execute_batch("CREATE TABLE browser_preferences(id INTEGER PRIMARY KEY,schema_version INTEGER,revision INTEGER,link_target TEXT,local_html TEXT);")?;
        conn.execute(
            "INSERT INTO browser_preferences VALUES(1,1,2,'system',?1)",
            params![r#"{"scripts":false,"network":{"custom":{"password_ref":"do-not-migrate"}}}"#],
        )?;
        Ok(())
    }
    #[test]
    fn scalar_reader_is_read_only_and_strict_about_schema_and_json_type() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.sqlite");
        {
            let conn = Connection::open(&path).unwrap();
            create_old(&conn).unwrap();
        }
        let before = std::fs::read(&path).unwrap();
        {
            let conn = Connection::open_with_flags(
                &path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
                    | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW,
            )
            .unwrap();
            assert_eq!(read_legacy_row(&conn), row(2, false, Link::System));
        }
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let conn = Connection::open(&path).unwrap();
        conn.execute(
            "UPDATE browser_preferences SET local_html=?1",
            [r#"{"scripts":"true"}"#],
        )
        .unwrap();
        assert!(matches!(
            read_legacy_row(&conn),
            Evidence::Value(LegacyRow { scripts: None, .. })
        ));
        conn.execute("UPDATE browser_preferences SET local_html='broken'", [])
            .unwrap();
        assert!(matches!(
            read_legacy_row(&conn),
            Evidence::Value(LegacyRow { scripts: None, .. })
        ));
        conn.execute("UPDATE browser_preferences SET schema_version=2", [])
            .unwrap();
        assert_eq!(read_legacy_row(&conn), Evidence::Invalid);
    }
    #[test]
    fn migration_commits_once_cas_preserves_source_and_new_row_wins() {
        let mut conn = Connection::open_in_memory().unwrap();
        create_old(&conn).unwrap();
        init_schema(&conn).unwrap();
        assert!(read(&conn).unwrap().is_none());
        let old = read_legacy_row(&conn);
        let first = initialize_once(&mut conn, |source| {
            Ok(legacy(
                read_legacy_row(source),
                Evidence::Missing,
                Evidence::Missing,
            ))
        })
        .unwrap();
        assert_eq!(
            (first.revision, first.scripts, first.link),
            (1, false, Link::System)
        );
        assert_eq!(
            initialize_once(&mut conn, |_| panic!("legacy accessed after commit")).unwrap(),
            first
        );
        assert_eq!(
            write(&mut conn, 0, true, Link::Ask).unwrap(),
            WriteOutcome::Conflict(first.clone())
        );
        let WriteOutcome::Accepted(next) = write(&mut conn, 1, false, Link::Ask).unwrap() else {
            panic!("expected accepted")
        };
        assert_eq!((next.revision, next.link), (2, Link::Ask));
        assert_eq!(read_legacy_row(&conn), old);
        assert_eq!(read(&conn).unwrap(), Some(next));
    }
    #[test]
    fn failed_migration_is_not_marked_and_can_retry() {
        let mut conn = Connection::open_in_memory().unwrap();
        init_schema(&conn).unwrap();
        conn.execute_batch("CREATE TRIGGER reject_migration BEFORE INSERT ON core_document_preferences BEGIN SELECT RAISE(ABORT,'fixture failure'); END;").unwrap();
        let input = legacy(
            row(4, true, Link::System),
            Evidence::Missing,
            Evidence::Missing,
        );
        assert!(initialize_once(&mut conn, |_| Ok(input.clone())).is_err());
        assert_eq!(read(&conn).unwrap(), None);
        conn.execute_batch("DROP TRIGGER reject_migration;")
            .unwrap();
        let saved = initialize_once(&mut conn, |_| Ok(input)).unwrap();
        assert_eq!(
            (saved.revision, saved.scripts, saved.link),
            (1, true, Link::System)
        );
    }
    #[test]
    fn plugin_is_never_a_legacy_link_target() {
        let p = resolve_legacy(&legacy(
            row(2, true, Link::Plugin),
            Evidence::Missing,
            Evidence::Missing,
        ));
        assert_eq!(p.link, Link::Ask);
        assert!(p.link_warning);
    }
    #[test]
    fn duplicate_scripts_and_temporary_read_errors_cannot_commit_enabled_policy() {
        let mut c = Connection::open_in_memory().unwrap();
        create_old(&c).unwrap();
        init_schema(&c).unwrap();
        for json in [
            r#"{"scripts":true,"scripts":false}"#,
            r#"{"scripts":false,"scripts":true}"#,
            r#"{"scripts":false,"scri\u0070ts":true}"#,
        ] {
            c.execute("UPDATE browser_preferences SET local_html=?1", [json])
                .unwrap();
            let old = read_legacy_row(&c);
            assert!(matches!(
                old,
                Evidence::Value(LegacyRow { scripts: None, .. })
            ));
            let invalid = resolve_legacy(&legacy(old, Evidence::Missing, Evidence::Value(true)));
            assert_eq!(
                (invalid.scripts, invalid.migration),
                (false, Status::Invalid)
            );
        }
        let blocked = legacy(
            row(3, true, Link::System),
            Evidence::Missing,
            Evidence::Unreadable,
        );
        let preview = resolve_legacy(&blocked);
        assert_eq!(
            (preview.scripts, preview.link, preview.migration),
            (false, Link::Ask, Status::Unreadable)
        );
        assert!(matches!(
            initialize_once(&mut c, |_| Ok(blocked)),
            Err(InitializeError::LegacyUnreadable)
        ));
        assert!(read(&c).unwrap().is_none());
        let success = initialize_once(&mut c, |_| {
            Ok(legacy(
                row(3, true, Link::System),
                Evidence::Missing,
                Evidence::Missing,
            ))
        })
        .unwrap();
        assert!(success.scripts);
    }
}
