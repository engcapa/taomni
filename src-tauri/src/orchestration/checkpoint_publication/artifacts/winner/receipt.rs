//! A reservation is committed before Git is allowed to write. Keep it even
//! when the process dies before acknowledging a ref. Readback never submits
//! another write, and never trusts a coincidentally matching ref on its own.
use super::*;

#[derive(Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Receipt {
    operation: String,
    binding: String,
    started: i64,
    saved: Option<i64>,
}

pub(super) struct Slot {
    key: String,
    binding: String,
}

impl Slot {
    pub(super) fn new(dispatch: &str, binding: String) -> Result<Self> {
        if !refs::segment(dispatch) || binding.len() != 64 || !refs::oid(&binding) {
            return Err(changed());
        }
        Ok(Self {
            key: format!("race.commit.v1.{dispatch}"),
            binding,
        })
    }

    pub(super) fn load(&self, s: &OrchestrationStore) -> Result<Option<Receipt>> {
        let Some(value) = read(s, &self.key)? else {
            return Ok(None);
        };
        let row: Receipt = serde_json::from_value(value).map_err(|_| changed())?;
        if row.binding != self.binding
            || !valid_token(&row.operation)
            || row.started <= 0
            || row.saved.is_some_and(|at| at < row.started)
        {
            return Err(changed());
        }
        Ok(Some(row))
    }

    pub(super) fn reserve(&self, s: &OrchestrationStore, now: i64) -> Result<Receipt> {
        if now <= 0 || self.load(s)?.is_some() {
            return Err(changed());
        }
        let row = Receipt {
            operation: Uuid::new_v4().to_string(),
            binding: self.binding.clone(),
            started: now,
            saved: None,
        };
        self.remember_origin(s, &row)?;
        self.record(s, &row, "pending", now)?;
        Ok(row)
    }

    pub(super) fn confirm(&self, s: &OrchestrationStore, mut row: Receipt, now: i64) -> Result<()> {
        if now < row.started || row.saved.is_some() || self.load(s)?.as_ref() != Some(&row) {
            return Err(changed());
        }
        row.saved = Some(now);
        self.record(s, &row, "saved", now)
    }

    /// Timeout is a prerequisite, not proof the previous writer stopped.
    /// The caller must hold a prepared absence transaction to close the slot.
    pub(super) fn interrupted(&self, s: &OrchestrationStore, now: i64) -> Result<Receipt> {
        let prior = self.proven(s)?;
        if prior.saved.is_some() || prior.started.checked_add(TTL).is_none_or(|end| now < end) {
            return Err(changed());
        }
        Ok(prior)
    }

    /// Produce a witnessed operation, not just a well-formed settings row.
    /// A private save may have an unacknowledged real Git effect; its one
    /// pending audit is accepted here, but disk and the target still need
    /// independent exact verification before anyone reports a branch state.
    pub(super) fn proven(&self, s: &OrchestrationStore) -> Result<Receipt> {
        let prior = self.load(s)?.ok_or_else(changed)?;
        if read(s, &origin_key(&prior))?.as_ref() != Some(&self.origin(&prior)?) {
            return Err(changed());
        }
        let matches: bool = s
            .conn
            .query_row(
                "SELECT COUNT(*)=1+(?3 IS NOT NULL)
                 AND COUNT(CASE WHEN actor='desktop:main' AND policy='race.commit.v1'
                      AND decision='ownerConfirmed' AND result='pending' AND created_at=?2
                      THEN 1 END)=1
                 AND COUNT(CASE WHEN actor='desktop:main' AND policy='race.commit.v1'
                      AND decision='ownerConfirmed' AND result='saved' AND created_at=?3
                      THEN 1 END)=(?3 IS NOT NULL)
              FROM audit_log WHERE operation_id=?1",
                params![prior.operation, prior.started, prior.saved],
                |r| r.get(0),
            )
            .map_err(|_| changed())?;
        if !matches {
            return Err(changed());
        }
        Ok(prior)
    }

    /// An exactly matching object on disk does not resurrect a closed
    /// operation or a different slot's UUID. Do not attest an old unwitnessed
    /// receipt, even if the ref currently happens to be present.
    pub(super) fn observed_status(
        &self,
        s: &OrchestrationStore,
        original: Option<&Receipt>,
        present: Result<bool>,
    ) -> Result<&'static str> {
        if self.load(s)?.as_ref() != original {
            return Err(changed());
        }
        if let Some(row) = original {
            if self.proven(s).as_ref().ok() != Some(row) {
                return Ok("uncertain");
            }
        }
        Ok(status(original, present))
    }

    /// Both the operation UUID and the slot identity are part of the
    /// witness this protocol inserts exactly once. It is not a defense
    /// against arbitrary database rewrites. Moving a genuine same-time UUID
    /// from another pending receipt cannot prove this dispatch reserved it.
    fn origin(&self, row: &Receipt) -> Result<Value> {
        Ok(json!({"version":1, "seal":digest(&(
            "race.commit-origin.v1", &self.key, &self.binding, &row.operation, row.started
        ))?}))
    }

    fn remember_origin(&self, s: &OrchestrationStore, row: &Receipt) -> Result<()> {
        if s.conn.is_autocommit() {
            return Err(changed());
        }
        let witness = self.origin(row)?;
        let key = origin_key(row);
        let inserted = s
            .conn
            .execute(
                "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)",
                params![key, witness.to_string(), row.started],
            )
            .map_err(|_| changed())?;
        if inserted != 1 || read(s, &key)?.as_ref() != Some(&witness) {
            return Err(changed());
        }
        Ok(())
    }

    pub(super) fn close_absent(
        &self,
        s: &OrchestrationStore,
        prior: &Receipt,
        now: i64,
    ) -> Result<()> {
        if s.conn.is_autocommit() || self.interrupted(s, now)? != *prior {
            return Err(changed());
        }
        let removed = s
            .conn
            .execute("DELETE FROM settings WHERE key=?1", [&self.key])
            .map_err(|_| changed())?;
        let audit = s
            .conn
            .execute(
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
             VALUES(?1,'desktop:main','race.commit.v1','ownerConfirmed','absenceConfirmed',?2)",
                params![prior.operation, now],
            )
            .map_err(|_| changed())?;
        if removed != 1 || audit != 1 || self.load(s)?.is_some() {
            return Err(changed());
        }
        Ok(())
    }

    fn record(&self, s: &OrchestrationStore, row: &Receipt, status: &str, now: i64) -> Result<()> {
        if s.conn.is_autocommit() {
            return Err(changed());
        }
        // Store no file names, branch names, source text or bearer token.
        write(s, &self.key, &json!(row), now)?;
        let inserted = s
            .conn
            .execute(
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
             VALUES(?1,'desktop:main','race.commit.v1','ownerConfirmed',?2,?3)",
                params![row.operation, status, now],
            )
            .map_err(|_| changed())?;
        if inserted != 1 || self.load(s)?.as_ref() != Some(row) {
            return Err(changed());
        }
        Ok(())
    }
}

// Kept after success or closure. No UPDATE, DELETE or synthetic backfill of
// witnesses: a legacy R2895 pending reservation has to remain uncertain.
// '@' is not a valid dispatch segment, so this cannot shadow a slot. Keeping
// the original prefix also strips witnesses from backups/restored profiles.
fn origin_key(row: &Receipt) -> String {
    format!("race.commit.v1.@origin.{}", row.operation)
}

/// An acknowledgement alone cannot prove the ref still exists. When the
/// acknowledgement was lost, the reserved operation and exact commit on disk
/// together suffice to establish current presence, not who wrote the ref.
pub(super) fn status(current: Option<&Receipt>, present: Result<bool>) -> &'static str {
    match (current, present) {
        (Some(_), Ok(true)) => "saved",
        (None, Ok(false)) => "absent",
        _ => "uncertain",
    }
}
