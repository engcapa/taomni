//! Match the live operation and its durable approval before accessing a
//! remote service. Each scope proves its own non-transferable decision.
use super::{Operation, OrchestrationStore, Result, Scope, denied, now_ms};

impl Operation {
    // Status and the cancellation watchdog observe the whole lifecycle.
    // A valid intermediate approval is never a permit to log in or publish.
    pub(super) fn verify_observed_receipt(
        &self,
        store: &OrchestrationStore,
        data: Option<&super::Projection>,
    ) -> Result<()> {
        #[cfg(target_os = "linux")]
        match self.approval.access.scope {
            Scope::SshRevision if data.is_none() => {
                if self.authentication.pending(self, store)? {
                    return Ok(());
                }
                return self.verify_receipt_pair(store, false);
            }
            Scope::SftpPublicText => return self.observe_text(store, data),
            _ => {}
        }
        self.verify_bound_receipt(store, data.is_some())
    }

    pub(super) fn verify_bound_receipt(
        &self,
        store: &OrchestrationStore,
        ready: bool,
    ) -> Result<()> {
        let review = &self.approval;
        let access = &review.access;
        #[cfg(target_os = "linux")]
        if access.scope == Scope::Debug {
            if !review.debug_sample()?.belongs(&self.id) {
                return Err(denied());
            }
            return self.verify_receipt_pair(store, ready);
        }
        if access.scope == Scope::TunnelHealth {
            if !review.tunnel()?.matches(&self.id) {
                return Err(denied());
            }
            return self.verify_receipt_pair(store, ready);
        }
        #[cfg(target_os = "linux")]
        if access.scope.worktree_selection() {
            review.selected()?.operation(&self.id)?;
            return self.verify_receipt_pair(store, ready);
        }
        #[cfg(target_os = "linux")]
        if !ready {
            if access.scope == Scope::SftpPublicText {
                return self.verify_text_read(store);
            }
            if access.scope == Scope::SshRevision && self.authentication.pending(self, store)? {
                return Err(denied());
            }
        }
        if access.scope == Scope::PublicDirectory
            || access.scope.remote_comparison()
            || access.scope.storage_inspection()
        {
            return self.verify_receipt_pair(store, ready);
        }
        if access.scope.mysql_wire() {
            return self.mysql_pair(store, if ready { "ready" } else { "reading" });
        }
        if !access.scope.bound_selection() {
            return Ok(());
        }
        if !review
            .remote()
            .map_err(|_| denied())?
            .selection_grant
            .as_ref()
            .is_some_and(|grant| grant.belongs_to(access.scope, &self.id))
        {
            return Err(denied());
        }
        self.verify_receipt_pair(store, ready)
    }

    // These operations require the original local row and audit decision at
    // each execution or network boundary. Their own grants remain strictly disjoint.
    fn verify_receipt_pair(&self, store: &OrchestrationStore, ready: bool) -> Result<()> {
        self.exact_receipt(store, if ready { "ready" } else { "reading" })
    }

    // A separate credential exchange for an in-flight HTTP cancellation
    // requires an explicit durable owner instruction. Token cancellation
    // alone (lock, expiry, task stop) never authorizes another login.
    #[cfg(target_os = "linux")]
    pub(super) fn verify_clickhouse_stop(&self, store: &OrchestrationStore) -> Result<()> {
        self.verify_http_stop(store, Scope::ClickhouseColumns)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn verify_trino_stop(&self, store: &OrchestrationStore) -> Result<()> {
        self.verify_http_stop(store, Scope::TrinoColumns)
    }
    #[cfg(target_os = "linux")]
    pub(super) fn verify_presto_stop(&self, store: &OrchestrationStore) -> Result<()> {
        self.verify_http_stop(store, Scope::PrestoColumns)
    }
    #[cfg(target_os = "linux")]
    pub(super) fn verify_oracle_stop(&self, store: &OrchestrationStore) -> Result<()> {
        self.verify_http_stop(store, Scope::OracleColumns)
    }
    #[cfg(target_os = "linux")]
    pub(super) fn verify_hbase_flags_stop(&self, store: &OrchestrationStore) -> Result<()> {
        self.verify_http_stop(store, Scope::HbaseFlags)
    }

    #[cfg(target_os = "linux")]
    fn verify_http_stop(&self, store: &OrchestrationStore, scope: Scope) -> Result<()> {
        let review = &self.approval;
        if review.access.scope != scope
            || !review
                .remote()
                .map_err(|_| denied())?
                .selection_grant
                .as_ref()
                .is_some_and(|g| g.belongs_to(scope, &self.id))
        {
            return Err(denied());
        }
        self.exact_receipt(store, "cancelling")
    }

    #[cfg(target_os = "linux")]
    pub(super) fn consumed_selection(&self, store: &OrchestrationStore) -> Result<()> {
        if !self.approval.access.scope.worktree_selection() {
            return Err(denied());
        }
        self.exact_receipt(store, "consumed")
    }

    pub(super) fn exact_receipt(&self, store: &OrchestrationStore, state: &str) -> Result<()> {
        let review = &self.approval;
        let access = &review.access;
        let now = now_ms();
        if self.stop.is_cancelled() != matches!(state, "cancelling" | "consumed")
            || now >= self.expires
            || review.token.is_empty()
            || review.resource.scope() != access.scope
        {
            return Err(denied());
        }
        let exact:bool=store.conn.query_row(
            "SELECT count(*)=1 AND count(CASE WHEN a.actor='desktop:main' AND a.policy=?2
             AND a.decision='confirmed' AND a.result=?3 AND a.created_at=r.started_at
             AND r.state=?3 AND r.generation=?4 AND r.task_id=?5 AND r.dispatch_id=?6 AND r.epoch=?7
             AND r.action=?8 AND r.target_digest=?9 AND r.expires_at=?10
             AND r.started_at<=r.updated_at AND r.updated_at<=?11 AND r.expires_at-r.started_at<=90000
             THEN 1 END)=1 FROM worker_session_receipts r JOIN audit_log a USING(operation_id)
             WHERE r.operation_id=?1",
            rusqlite::params![self.id,review.receipt_policy(),state,access.generation,access.task,access.dispatch,
                access.epoch,access.scope.action(),review.resource.digest(),self.expires,now],
            |row|row.get(0)
        ).map_err(|_|denied())?;
        if !exact {
            return Err(denied());
        }
        Ok(())
    }
}
