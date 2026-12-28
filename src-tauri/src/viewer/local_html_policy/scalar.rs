use super::{Evidence, LegacyRow, Link};
use rusqlite::{Connection, OptionalExtension};

/// Select only known scalar fields. The caller owns the DB or verified
/// read-only legacy file handle (including path, symlink and profile checks).
/// No legacy default is materialized, and no table is created or repaired.
pub(crate) fn read_legacy_row(conn: &Connection) -> Evidence<LegacyRow> {
    let found = conn
        .query_row(
            "SELECT type FROM main.sqlite_master WHERE name='browser_preferences' COLLATE NOCASE",
            [],
            |r| r.get::<_, String>(0),
        )
        .optional();
    match found {
        Ok(None) => return Evidence::Missing,
        Ok(Some(kind)) if kind == "table" => {}
        Ok(Some(_)) => return Evidence::Invalid,
        Err(_) => return Evidence::Unreadable,
    }
    // An ordinary singleton is the only supported shape. Do not select an
    // arbitrary duplicate row or evaluate a generated permission expression.
    let shape = conn.query_row(
        "SELECT count(*) = 5 AND sum(hidden) = 0
            AND sum(name='id' AND pk=1 AND upper(type)='INTEGER') = 1
            AND sum(pk > 0) = 1
         FROM pragma_table_xinfo('browser_preferences', 'main')
         WHERE name IN ('id','schema_version','revision','link_target','local_html')",
        [],
        |row| row.get::<_, bool>(0),
    );
    match shape {
        Ok(true) => {}
        Ok(false) => return Evidence::Invalid,
        Err(_) => return Evidence::Unreadable,
    }
    let singleton = conn.query_row(
        "SELECT NOT EXISTS (SELECT 1 FROM main.browser_preferences WHERE id IS NOT 1)",
        [],
        |row| row.get::<_, bool>(0),
    );
    match singleton {
        Ok(true) => {}
        Ok(false) => return Evidence::Invalid,
        Err(_) => return Evidence::Unreadable,
    }
    let row = conn.query_row(
        "SELECT schema_version, revision,
          CASE WHEN typeof(local_html)='text' AND length(CAST(local_html AS BLOB))<=65536 AND instr(local_html, char(0))=0 AND json_valid(local_html)
            THEN CASE WHEN json_type(local_html)='object' AND
              (SELECT count(*) FROM json_each(local_html) WHERE key='scripts')=1
              THEN (SELECT type FROM json_each(local_html) WHERE key='scripts') END END,
          CASE WHEN typeof(link_target)='text' AND length(link_target)<=8 THEN link_target END
          FROM main.browser_preferences WHERE id=1", [], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<String>>(2)?, r.get::<_, Option<String>>(3)?))
    }).optional();
    match row {
        Ok(None) => Evidence::Missing,
        Ok(Some((1, rev, scripts, link))) if rev >= 0 => Evidence::Value(LegacyRow {
            revision: rev as u64,
            scripts: match scripts.as_deref() {
                Some("true") => Some(true),
                Some("false") => Some(false),
                _ => None,
            },
            link: match link.as_deref() {
                Some("internal") => Some(Link::Ask),
                Some("system") => Some(Link::System),
                _ => None,
            },
        }),
        Ok(Some(_)) => Evidence::Invalid,
        Err(_) => Evidence::Unreadable,
    }
}
