//! A cursor and every measured record in its batch commit together. The
//! previous cursor is a compare-and-swap guard against a stale reader, an
//! intervening retention decision, or another open of the same file.
use super::*;
use crate::orchestration::{
    scheduler::store_err,
    usage_ledger::{CanonicalUsageInput, messages::Measurement},
};
use rusqlite::{OptionalExtension, params};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Cursor {
    pub generation: i64,
    pub offset: i64,
    pub prefix: String,
    pub cumulative: Option<String>,
    pub updated: i64,
}

pub(super) struct Batch<'a> {
    pub scope: &'a str,
    pub file: &'a str,
    pub expected: Option<&'a Cursor>,
    pub next: &'a Cursor,
    pub inputs: &'a [(CanonicalUsageInput, Measurement)],
    pub bytes: u64,
}

pub(super) trait Sink {
    fn cursor(&self, scope: &str, file: &str) -> Result<Option<Cursor>>;
    fn write(&mut self, batch: &Batch<'_>, report: &ScanReport) -> Result<()>;
}

impl Cursor {
    pub fn load(s: &OrchestrationStore, scope: &str, file: &str) -> Result<Option<Self>> {
        s.conn
            .query_row(
                "SELECT generation,byte_offset,prefix_hash,last_cumulative_json,updated_at_ms
            FROM usage_scan_cursors WHERE account_scope=?1 AND file_id=?2",
                params![scope, file],
                |row| {
                    Ok(Self {
                        generation: row.get(0)?,
                        offset: row.get(1)?,
                        prefix: row.get(2)?,
                        cumulative: row.get(3)?,
                        updated: row.get(4)?,
                    })
                },
            )
            .optional()
            .map_err(|e| store_err("load usage cursor", e))
    }
}

impl Batch<'_> {
    pub fn commit(&self, s: &mut OrchestrationStore) -> Result<()> {
        if s.conn.is_autocommit() {
            return s.atomic(|s| self.commit(s));
        }
        if self.next.offset < 0
            || self.next.generation <= 0
            || Cursor::load(s, self.scope, self.file)?.as_ref() != self.expected
        {
            return Err(stale());
        }
        for (input, basis) in self.inputs {
            s.upsert_measured_usage(input, *basis, self.next.updated)?;
        }
        s.conn.execute(
            "INSERT INTO usage_scan_cursors
             (account_scope,file_id,generation,byte_offset,prefix_hash,last_cumulative_json,updated_at_ms)
             VALUES (?1,?2,?3,?4,?5,?6,?7)
             ON CONFLICT(account_scope,file_id) DO UPDATE SET
               generation=excluded.generation,byte_offset=excluded.byte_offset,
               prefix_hash=excluded.prefix_hash,last_cumulative_json=excluded.last_cumulative_json,
               updated_at_ms=excluded.updated_at_ms",
            params![self.scope,self.file,self.next.generation,self.next.offset,self.next.prefix,self.next.cumulative,self.next.updated],
        ).map_err(|e|store_err("commit usage cursor",e))?;
        Ok(())
    }
}

impl Sink for OrchestrationStore {
    fn cursor(&self, scope: &str, file: &str) -> Result<Option<Cursor>> {
        Cursor::load(self, scope, file)
    }
    fn write(&mut self, batch: &Batch<'_>, _: &ScanReport) -> Result<()> {
        batch.commit(self)
    }
}
