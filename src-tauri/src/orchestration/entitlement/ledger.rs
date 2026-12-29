//! Keep every signed revision. A page contains the latest revision of each
//! cycle under one high-water mark, ordered by the last accepted import.
use super::{Balance, OrchestrationStore, Result, changed, comparison, fingerprint, invalid};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const PAGE: usize = 12;

pub(crate) fn migrate(conn: &Connection) -> std::result::Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS billing_subscription_balances (
            id INTEGER PRIMARY KEY,
            profile_generation TEXT NOT NULL,
            series_ref TEXT NOT NULL CHECK(length(series_ref)=64),
            cycle_ref TEXT NOT NULL CHECK(length(cycle_ref)=64),
            cycle_start_ms INTEGER NOT NULL,
            cycle_end_ms INTEGER NOT NULL CHECK(cycle_end_ms>cycle_start_ms),
            revision INTEGER NOT NULL CHECK(revision>0),
            envelope TEXT NOT NULL CHECK(length(envelope) BETWEEN 1 AND 16384),
            received_at_ms INTEGER NOT NULL,
            UNIQUE(cycle_ref,revision)
         );
         CREATE INDEX IF NOT EXISTS subscription_by_profile ON billing_subscription_balances(profile_generation,id DESC);
         CREATE INDEX IF NOT EXISTS subscription_by_plan ON billing_subscription_balances(series_ref,cycle_start_ms,cycle_end_ms);
         CREATE TRIGGER IF NOT EXISTS immutable_subscription_update BEFORE UPDATE ON billing_subscription_balances
         BEGIN SELECT RAISE(ABORT,'immutable subscription balance'); END;
         CREATE TRIGGER IF NOT EXISTS immutable_subscription_delete BEFORE DELETE ON billing_subscription_balances
         BEGIN SELECT RAISE(ABORT,'retain subscription balance'); END;
         CREATE TRIGGER IF NOT EXISTS immutable_subscription_insert BEFORE INSERT ON billing_subscription_balances
         WHEN EXISTS(SELECT 1 FROM billing_subscription_balances WHERE id=NEW.id)
           OR EXISTS(SELECT 1 FROM billing_subscription_balances WHERE cycle_ref=NEW.cycle_ref AND revision>=NEW.revision)
           OR EXISTS(SELECT 1 FROM billing_subscription_balances WHERE series_ref=NEW.series_ref
              AND cycle_start_ms<NEW.cycle_end_ms AND cycle_end_ms>NEW.cycle_start_ms
              AND (cycle_ref!=NEW.cycle_ref OR cycle_start_ms!=NEW.cycle_start_ms OR cycle_end_ms!=NEW.cycle_end_ms))
         BEGIN SELECT RAISE(ABORT,'duplicate or overlapping subscription balance'); END;
         PRAGMA user_version=29;"
    ).map_err(|e|format!("schema v29 subscription balances: {e}"))?;
    tx.commit().map_err(|e| e.to_string())
}

struct Fact {
    id: i64,
    series: String,
    cycle: String,
    start: i64,
    end: i64,
    revision: i64,
    raw: String,
    received: i64,
}

const SELECT:&str="SELECT b.id,b.series_ref,b.cycle_ref,b.cycle_start_ms,b.cycle_end_ms,
    b.revision,b.envelope,b.received_at_ms FROM billing_subscription_balances b WHERE b.profile_generation=?1";

impl Fact {
    fn from(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            series: row.get(1)?,
            cycle: row.get(2)?,
            start: row.get(3)?,
            end: row.get(4)?,
            revision: row.get(5)?,
            raw: row.get(6)?,
            received: row.get(7)?,
        })
    }
    fn check(&self, s: &OrchestrationStore) -> Result<Balance> {
        self.authenticate()?.validate(s, self.received)
    }

    fn authenticate(&self) -> Result<Balance> {
        let balance: Balance = super::authenticate(&self.raw)?;
        if balance.cycle() != self.cycle
            || balance.series() != self.series
            || balance.revision != self.revision
            || balance.cycle_start_ms != self.start
            || balance.cycle_end_ms != self.end
        {
            return Err(invalid());
        }
        Ok(balance)
    }
}

pub(super) struct Latest {
    pub balance: Balance,
    pub(super) raw: String,
}

// The issued balance and its indexed fields are authenticated without a
// SQLite guard. Session and credential ownership are checked under the next
// guard before any caller may use the signed amounts.
pub(super) struct Captured(Fact);

pub(super) struct Issued {
    balance: Balance,
    raw: String,
    received: i64,
}

impl Captured {
    pub fn authenticate(self) -> Result<Issued> {
        let balance = self.0.authenticate()?;
        Ok(Issued {
            balance,
            raw: self.0.raw,
            received: self.0.received,
        })
    }
}

impl Issued {
    pub fn check(self, s: &OrchestrationStore) -> Result<Latest> {
        Ok(Latest {
            balance: self.balance.validate(s, self.received)?,
            raw: self.raw,
        })
    }
}

pub(super) fn latest(s: &OrchestrationStore, cycle: &str) -> Result<Option<Latest>> {
    capture(s, cycle)?
        .map(|row| row.authenticate()?.check(s))
        .transpose()
}

pub(super) fn capture(s: &OrchestrationStore, cycle: &str) -> Result<Option<Captured>> {
    if cycle.len() != 64 || !cycle.bytes().all(|v| v.is_ascii_hexdigit()) {
        return Err(invalid());
    }
    let current = s
        .conn
        .query_row(
            &format!("{SELECT} AND b.cycle_ref=?2 ORDER BY b.revision DESC LIMIT 1"),
            params![s.generation(), cycle],
            Fact::from,
        )
        .optional()
        .map_err(|_| invalid())?;
    Ok(current.map(Captured))
}

// A shared subscription keeps one signed revision stream per issuer cycle.
// Use its unique (cycle_ref, revision) index, never a similarly named account.
pub(super) fn capture_revision(
    s: &OrchestrationStore,
    cycle: &str,
    revision: i64,
) -> Result<Captured> {
    s.conn
        .query_row(
            &format!("{SELECT} AND b.cycle_ref=?2 AND b.revision=?3"),
            params![s.generation(), cycle, revision],
            Fact::from,
        )
        .optional()
        .map_err(|_| invalid())?
        .map(Captured)
        .ok_or_else(changed)
}

pub(super) struct Change {
    pub summary: Value,
    pub digest: [u8; 32],
    pub replay: bool,
    pub(super) balance: Balance,
}

impl Change {
    pub(super) fn prepare(s: &OrchestrationStore, raw: &str, now: i64) -> Result<Self> {
        let balance = Balance::verified(s, raw, now)?;
        let previous = latest(s, &balance.cycle())?;
        let replay = previous.as_ref().is_some_and(|p| p.raw == raw);
        if let Some(old) = previous.as_ref().map(|v| &v.balance) {
            if !replay
                && (old.revision >= balance.revision
                    || old.report_id != balance.report_id
                    || old.cycle_end_ms != balance.cycle_end_ms
                    || old.currency != balance.currency
                    || old.observed_at_ms > balance.observed_at_ms
                    || old.issued_at_ms > balance.issued_at_ms
                    || old.identity.instance == balance.identity.instance
                        && old.identity.generation > balance.identity.generation)
            {
                return Err(changed());
            }
        } else if s
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM billing_subscription_balances WHERE series_ref=?1
              AND cycle_start_ms<?2 AND cycle_end_ms>?3)",
                params![
                    balance.series(),
                    balance.cycle_end_ms,
                    balance.cycle_start_ms
                ],
                |r| r.get::<_, bool>(0),
            )
            .map_err(|_| invalid())?
        {
            return Err(changed());
        }
        let (local, proof) = comparison::current(s, &balance)?;
        let summary = json!({"balance":balance.view(),
            "previous":previous.as_ref().map(|old|old.balance.view()),"replay":replay,"detail":local});
        let digest = fingerprint(&json!([
            hex::encode(Sha256::digest(raw)),
            proof,
            summary,
            previous.map(|p| hex::encode(Sha256::digest(p.raw)))
        ]));
        Ok(Self {
            balance,
            summary,
            digest,
            replay,
        })
    }

    pub(super) fn install(&self, s: &OrchestrationStore, raw: &str, now: i64) -> Result<()> {
        if s.conn.is_autocommit() {
            return Err(invalid());
        }
        if !self.replay {
            let b = &self.balance;
            s.conn.execute(
                "INSERT INTO billing_subscription_balances(profile_generation,series_ref,cycle_ref,
                    cycle_start_ms,cycle_end_ms,revision,envelope,received_at_ms)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
                params![s.generation(),b.series(),b.cycle(),b.cycle_start_ms,b.cycle_end_ms,b.revision,raw,now]
            ).map_err(|_|invalid())?;
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Cursor {
    watermark: String,
    before: String,
}

pub(super) fn history(s: &OrchestrationStore, cursor: Option<Cursor>) -> Result<Value> {
    let mark:i64=s.conn.query_row(
        "SELECT COALESCE(MAX(id),0) FROM billing_subscription_balances WHERE profile_generation=?1",
        [s.generation()],|r|r.get(0)).map_err(|_|invalid())?;
    let before = match cursor {
        Some(c) if c.watermark == mark.to_string() => {
            let id = c.before.parse::<i64>().map_err(|_| changed())?;
            if !(1..=mark).contains(&id) || c.before != id.to_string() {
                return Err(changed());
            }
            id
        }
        Some(_) => return Err(changed()),
        None => mark.checked_add(1).ok_or_else(invalid)?,
    };
    let mut statement = s
        .conn
        .prepare(&format!(
            "{SELECT} AND b.id<?2 AND NOT EXISTS(
        SELECT 1 FROM billing_subscription_balances next
        WHERE next.cycle_ref=b.cycle_ref AND next.revision>b.revision)
        ORDER BY b.id DESC LIMIT ?3"
        ))
        .map_err(|_| invalid())?;
    let rows = statement
        .query_map(
            params![s.generation(), before, (PAGE + 1) as i64],
            Fact::from,
        )
        .map_err(|_| invalid())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|_| invalid())?;
    let mut items = Vec::new();
    let mut unverified = 0;
    for row in rows.iter().take(PAGE) {
        match row.check(s) {
            Ok(balance) => items.push(balance.view()),
            Err(_) => unverified += 1,
        }
    }
    let cursor = (rows.len() > PAGE)
        .then(|| json!({"watermark":mark.to_string(),"before":rows[PAGE-1].id.to_string()}));
    Ok(json!({"status":"history","items":items,"unverified":unverified,"cursor":cursor}))
}
