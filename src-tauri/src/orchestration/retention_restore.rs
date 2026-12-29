//! Reapply the local user's already executed database deletions to a restored
//! snapshot. Never import a deletion decision from an archive. File and Git
//! operations cannot be replayed and always require a new review.
use super::*;
use crate::orchestration::store::{now_ms, schema};
use rusqlite::{Connection, OpenFlags};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const PREFIX: &str = "retention.erased.v1.";
const FAILURE: &str = "Cannot reconcile local archived-data deletions";

#[derive(Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Clone)]
struct Archive {
    run: String,
    owner: String,
    archived: i64,
}

fn key(archive: &Archive, row: &Row) -> Result<String> {
    let encoded = serde_json::to_vec(&(archive, row)).map_err(|_| denied())?;
    Ok(format!("{PREFIX}{}", hex::encode(Sha256::digest(encoded))))
}

pub(super) fn remember(
    conn: &Connection,
    manifest: &Manifest,
    owner: &str,
    now: i64,
) -> Result<()> {
    let archive = Archive {
        run: manifest.run.clone(),
        owner: owner.to_owned(),
        archived: manifest.archived,
    };
    let value = serde_json::to_string(&archive).map_err(|_| denied())?;
    for row in &manifest.rows {
        conn.execute(
            "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)
             ON CONFLICT(key) DO NOTHING",
            params![key(&archive, row)?, value, now],
        )
        .map_err(|e| store_err("remember archived deletion", e))?;
    }
    Ok(())
}

#[derive(Default)]
pub(crate) struct LocalDecisions {
    policy: Option<Policy>,
    proofs: BTreeMap<Archive, BTreeSet<String>>,
}

fn read(conn: &Connection) -> std::result::Result<LocalDecisions, String> {
    schema::verify_read_only_schema(conn)?;
    let mut decisions = LocalDecisions::default();
    let mut stmt = conn
        .prepare(
            "SELECT key,value_json FROM settings WHERE key=?1 OR key GLOB 'retention.erased.v1.*'",
        )
        .map_err(|_| FAILURE)?;
    let entries = stmt
        .query_map([POLICY], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })
        .map_err(|_| FAILURE)?;
    for entry in entries {
        let (name, raw) = entry.map_err(|_| FAILURE)?;
        if name == POLICY {
            let policy: Policy = serde_json::from_str(&raw).map_err(|_| FAILURE)?;
            policy.validate().map_err(|_| FAILURE)?;
            decisions.policy = Some(policy);
        } else {
            if !name
                .strip_prefix(PREFIX)
                .is_some_and(|v| v.len() == 64 && v.bytes().all(|c| c.is_ascii_hexdigit()))
            {
                return Err(FAILURE.into());
            }
            let archive: Archive = serde_json::from_str(&raw).map_err(|_| FAILURE)?;
            decisions.proofs.entry(archive).or_default().insert(name);
        }
    }
    Ok(decisions)
}

pub(crate) fn before_replace(path: &Path) -> std::result::Result<LocalDecisions, String> {
    // The restore owner has already acquired exclusive profile access. Do
    // not create a new file or follow linked database/sidecar entries.
    let mut present = false;
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut file = path.as_os_str().to_owned();
        file.push(suffix);
        match std::fs::symlink_metadata(file) {
            Ok(meta) => {
                crate::plugin::data_contract::require_file(&meta).map_err(|_| FAILURE)?;
                if suffix.is_empty() {
                    present = true;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(FAILURE.into()),
        }
    }
    if !present {
        return Ok(LocalDecisions::default());
    }
    let pin = crate::orchestration::store::snapshot::Pinned::existing(path)?;
    let conn =
        Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|_| FAILURE)?;
    let decisions = read(&conn)?;
    conn.close().map_err(|_| FAILURE)?;
    pin.verify()?;
    Ok(decisions)
}

impl LocalDecisions {
    fn replay(&self, conn: &Connection, now: i64) -> Result<usize> {
        conn.execute(
            "DELETE FROM settings WHERE key GLOB 'retention.erased.v1.*' OR key=?1",
            [PENDING],
        )
        .map_err(|e| store_err("discard imported deletion decisions", e))?;
        if let Some(policy) = &self.policy {
            conn.execute(
                "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)
                 ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at",
                params![POLICY, json!(policy).to_string(), now],
            ).map_err(|e|store_err("retain local expiry policy",e))?;
        }
        let mut count = 0;
        for (archive, keys) in &self.proofs {
            // Carry decisions through multiple restores, including snapshots
            // where the archived Run itself was absent.
            let value = serde_json::to_string(archive).map_err(|_| denied())?;
            for name in keys {
                conn.execute(
                    "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)",
                    params![name, value, now],
                )
                .map_err(|e| store_err("restore deletion proof", e))?;
            }
            if checked_archive(conn, &archive.run, &archive.owner, now)? != Some(archive.archived) {
                continue;
            }
            // Reuse all protection predicates, including unread deliveries,
            // open references and billing holds. Age alone never authorizes
            // additional deletions when restoring an older backup.
            let mut matches = Vec::new();
            for (kind, sql) in [
                (Kind::Message, MESSAGE_ROWS),
                (Kind::Audit, AUDIT_ROWS),
                (Kind::Usage, USAGE_ROWS),
                (Kind::Snapshot, SNAPSHOT_ROWS),
            ] {
                let unpaged = sql.strip_suffix(" LIMIT 101").ok_or_else(denied)?;
                let mut query = conn
                    .prepare(unpaged)
                    .map_err(|e| store_err("check restored data", e))?;
                let rows = query
                    .query_map(params![archive.run, now], |r| {
                        Ok(Row {
                            kind,
                            id: r.get(0)?,
                            fingerprint: hex::encode(Sha256::digest(r.get_ref(1)?.as_bytes()?)),
                        })
                    })
                    .map_err(|e| store_err("read restored data", e))?;
                for row in rows {
                    let row = row.map_err(|e| store_err("decode restored data", e))?;
                    if keys.contains(&key(archive, &row)?) {
                        matches.push(row);
                    }
                }
            }
            expire_rows(conn, &matches)?;
            count += matches.len();
        }
        Ok(count)
    }

    /// Runs inside the existing file rollback journal, before it can commit.
    pub(crate) fn after_replace(&self, path: &Path) -> std::result::Result<(), String> {
        let pin = crate::orchestration::store::snapshot::Pinned::existing(path)?;
        let mut conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(|_| FAILURE)?;
        schema::verify_read_only_schema(&conn)?;
        conn.execute_batch(
            "PRAGMA secure_delete=ON; PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;",
        )
        .map_err(|_| FAILURE)?;
        if !self.proofs.is_empty() {
            schema::initialize_connection(&conn)?;
            conn.execute_batch("PRAGMA journal_mode=DELETE; PRAGMA synchronous=FULL;")
                .map_err(|_| FAILURE)?;
        }
        let tx = conn.transaction().map_err(|_| FAILURE)?;
        self.replay(&tx, now_ms()).map_err(|_| FAILURE)?;
        pin.verify()?;
        tx.commit().map_err(|_| FAILURE)?;
        conn.close().map_err(|_| FAILURE)?;
        pin.verify()
    }
}
