//! Causal, immutable snapshots for opt-in replication. Only the data owner calls
//! run(), inside the SAME write transaction as the application tables. Network
//! calls are always made after that transaction has committed.
mod body;
mod journal;
mod key;
mod merge;
pub use key::Key;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;
use zeroize::Zeroize;

pub type Result<T> = std::result::Result<T, String>;
pub type Fields = BTreeMap<String, String>;
pub type Document = BTreeMap<String, Fields>;

#[derive(Clone, Copy, Eq, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Notes,
    Totp,
}

impl Kind {
    fn tag(self) -> u8 {
        match self {
            Self::Notes => 1,
            Self::Totp => 2,
        }
    }
    pub fn limit(self) -> usize {
        match self {
            Self::Notes => 64 * 1024 * 1024,
            Self::Totp => 3 * 1024 * 1024,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Packet {
    pub op: Uuid,
    pub data: String,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Approval {
    pub proof: String,
    // Both IPC envelopes use internally tagged serde enums. Their buffered
    // maps preserve JSON object keys as strings, including numeric indices.
    pub choices: BTreeMap<String, usize>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "camelCase", deny_unknown_fields)]
pub enum Action {
    Status,
    Receive {
        packet: Packet,
    },
    Plan {
        listed: BTreeSet<Uuid>,
        approval: Option<Approval>,
    },
    Ack {
        op: Uuid,
    },
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub known: BTreeSet<Uuid>,
    pub pending: Option<Packet>,
    pub review: Option<Review>,
    pub changed: Vec<String>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    pub proof: String,
    pub local: usize,
    pub excluded: usize,
    pub additions: usize,
    pub updates: usize,
    pub deletions: usize,
    pub removals: usize,
    pub uploads: usize,
    #[serde(default)]
    pub merged_bodies: usize,
    pub conflicts: Vec<Conflict>,
}

#[derive(Serialize, Deserialize)]
pub struct Conflict {
    pub label: String,
    pub field: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    pub options: Vec<String>,
    pub sources: Vec<Option<Uuid>>,
}

pub trait Replica {
    fn read(&self, db: &Connection, key: &Key) -> Result<Document>;
    fn write(
        &self,
        db: &Connection,
        key: &Key,
        before: &Document,
        after: &Document,
    ) -> Result<Vec<String>>;
    fn excluded(&self, _: &Connection) -> Result<usize> {
        Ok(0)
    }
    fn count(&self, doc: &Document) -> usize {
        doc.len()
    }
    /// Domain allowlist. Never return a TOTP seed, full identity or local fingerprint.
    fn describe(
        &self,
        id: &str,
        fields: &Fields,
        field: &str,
        value: &str,
    ) -> Result<(String, String)>;
    fn normalize(&self, _: &mut Document) -> Result<()> {
        Ok(())
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Cell {
    rev: Uuid,
    value: String,
}
impl Drop for Cell {
    fn drop(&mut self) {
        self.value.zeroize()
    }
}
type Row = BTreeMap<String, Cell>;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    op: Uuid,
    parents: BTreeSet<Uuid>,
    rows: BTreeMap<String, Row>,
}

const LIVE: &str = "$live";
impl Snapshot {
    fn check(&self, op: Uuid) -> Result<()> {
        if self.op != op
            || op.is_nil()
            || self.parents.contains(&op)
            || self.parents.contains(&Uuid::nil())
            || self.rows.iter().any(|(id, row)| {
                id.is_empty()
                    || !matches!(row.get(LIVE).map(|c| c.value.as_str()), Some("0" | "1"))
                    || row
                        .values()
                        .any(|c| c.rev != op && !self.parents.contains(&c.rev))
            })
        {
            return Err("INTEGRITY".into());
        }
        Ok(())
    }

    fn ids(&self) -> BTreeSet<Uuid> {
        self.parents.iter().copied().chain([self.op]).collect()
    }
    fn visible(&self) -> Document {
        self.rows
            .iter()
            .filter(|(_, row)| row[LIVE].value == "1")
            .map(|(k, row)| (k.clone(), fields(row)))
            .collect()
    }
}

fn fields(row: &Row) -> Fields {
    row.iter()
        .filter(|(k, _)| k.as_str() != LIVE)
        .map(|(k, v)| (k.clone(), v.value.clone()))
        .collect()
}

pub fn run(owner: &dyn Replica, db: &Connection, key: &Key, action: Action) -> Result<Outcome> {
    if db.is_autocommit() {
        return Err("LOCAL_IO".into());
    }
    journal::execute(owner, db, key, action)
}

#[cfg(test)]
mod tests;
