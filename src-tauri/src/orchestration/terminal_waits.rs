//! Terminal actors cannot answer another question or consume an outstanding
//! approval. Preserve the original wait receipts, without creating an answer,
//! a permission decision, consumption or delivery evidence.
use super::contract::OrchestrationError;
use super::scheduler::store_err;
use super::store::OrchestrationStore;
use rusqlite::params;

impl OrchestrationStore {
    /// Called only in the confirmed-stop writer transaction for the original
    /// dispatch. Use the same cancellation and expiry states as abandonment,
    /// without changing any answered or consumed history.
    pub(super) fn close_terminal_waits(
        &mut self,
        dispatch_id: &str,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        self.conn
            .execute(
                "UPDATE questions SET status = 'cancelled', updated_at = ?2
                 WHERE dispatch_id = ?1 AND status = 'open'",
                params![dispatch_id, now],
            )
            .map_err(|e| store_err("close terminal actor questions", e))?;
        self.conn
            .execute(
                "UPDATE approvals SET state = 'expired', version = version + 1
                 WHERE dispatch_id = ?1 AND state IN ('open', 'allowed') AND consumed_at IS NULL",
                [dispatch_id],
            )
            .map_err(|e| store_err("expire terminal actor approvals", e))?;
        Ok(())
    }

    /// Archive and Run settlement must fail closed even for old profiles
    /// with terminal attempts that predate the confirmed-stop closure.
    /// Never close old waits as a side effect of checking eligibility.
    pub(super) fn has_unresolved_waits(&self, run_id: &str) -> Result<bool, OrchestrationError> {
        self.conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM questions q JOIN dispatches d ON d.id=q.dispatch_id
                     JOIN tasks t ON t.id=d.task_id WHERE t.run_id=?1 AND q.status='open')
                 OR EXISTS(SELECT 1 FROM approvals a WHERE a.run_id=?1
                     AND (a.state='open' OR (a.state='allowed' AND a.consumed_at IS NULL)))",
                [run_id],
                |row| row.get(0),
            )
            .map_err(|e| store_err("check unresolved run waits", e))
    }
}
