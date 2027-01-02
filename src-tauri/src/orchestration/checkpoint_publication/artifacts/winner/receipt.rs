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
