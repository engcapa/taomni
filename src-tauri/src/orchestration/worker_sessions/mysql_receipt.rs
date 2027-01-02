//! A MySQL-wire socket is not a credential grant. Remember the exact
//! locally-created operation events, indexed by their existing sequence
//! keys. A generic stop, timeout or restored historical pair has no
//! owner-cancel witness and cannot create a second authenticated channel.
use super::{
    Operation, OrchestrationService, OrchestrationStore, Result, Review, Scope, denied, now_ms,
};
use rusqlite::params;
use std::{
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

pub(super) struct Witnesses {
    deadline: Option<Instant>,
    retired: AtomicBool,
    opened: OnceLock<u64>,
    owner_cancelled: OnceLock<u64>,
}

impl Witnesses {
    pub(super) fn new(scope: Scope, remaining_ms: i64) -> Self {
        let deadline = scope
            .mysql_wire()
            .then(|| {
                Instant::now().checked_add(Duration::from_millis(
                    u64::try_from(remaining_ms).unwrap_or(0),
                ))
            })
            .flatten();
        Self {
            deadline,
            retired: false.into(),
            opened: OnceLock::new(),
            owner_cancelled: OnceLock::new(),
        }
    }
    fn live(&self, expires: i64) -> bool {
        if self.deadline.is_none_or(|until| Instant::now() >= until) || now_ms() >= expires {
            self.retired.store(true, Ordering::Release);
        }
        !self.retired.load(Ordering::Acquire)
    }
}

impl Scope {
    pub(super) fn mysql_wire(self) -> bool {
        matches!(
            self,
            Self::MysqlColumns | Self::MysqlIndexes | Self::MariaColumns
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    Read,
    Control,
}

impl Operation {
    pub(super) fn opened_mysql(&self, seq: u64) -> Result<()> {
        if self.approval.access.scope.mysql_wire() {
            self.mysql_witness.opened.set(seq).map_err(|_| denied())?;
        }
        Ok(())
    }

    fn mysql_event(&self, s: &OrchestrationStore, seq: u64, state: &str) -> Result<()> {
        let seq = i64::try_from(seq).map_err(|_| denied())?;
        let a = &self.approval.access;
        let body =
            serde_json::json!({"operationId":self.id,"state":state,"action":a.scope.action()});
        let exact: bool = s.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM events e JOIN worker_session_receipts r ON r.operation_id=?2
             WHERE e.seq=?1 AND e.generation=?3 AND e.run_id=?4 AND e.entity_id=?5
               AND e.revision=?6 AND e.event_type='domain.session.operation'
               AND e.projection_json=?7 AND e.created_at=CASE WHEN ?8='reading' THEN r.started_at ELSE r.updated_at END)",
            params![seq,self.id,a.generation,a.run,a.dispatch,a.epoch,body.to_string(),state], |r| r.get(0),
        ).map_err(|_| denied())?;
        if !exact {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) fn mysql_pair(&self, s: &OrchestrationStore, state: &str) -> Result<()> {
        let review = &self.approval;
        let scope = review.access.scope;
        if !scope.mysql_wire()
            || !self.mysql_witness.live(self.expires)
            || !matches!(state, "reading" | "ready" | "cancelling")
        {
            return Err(denied());
        }
        let remote = review.remote().map_err(|_| denied())?;
        if remote.source.target.scope() != scope
            || match scope {
                Scope::MariaColumns => !remote
                    .selection_grant
                    .as_ref()
                    .is_some_and(|g| g.belongs_to(scope, &self.id)),
                _ => remote.selection_grant.is_some(),
            }
        {
            return Err(denied());
        }
        self.exact_receipt(s, state)?;
        let start = *self.mysql_witness.opened.get().ok_or_else(denied)?;
        self.mysql_event(s, start, "reading")?;
        match (state, self.mysql_witness.owner_cancelled.get()) {
            ("cancelling", Some(&seq)) if seq > start => self.mysql_event(s, seq, state),
            ("reading" | "ready", None) => Ok(()),
            _ => Err(denied()),
        }
    }

    pub(super) fn observe_mysql(&self) -> Result<()> {
        let review = &self.approval;
        let _reader = review.gate.lock().map_err(|_| denied())?;
        review.resource.check()?;
        let owner = review.owner.upgrade().ok_or_else(denied)?;
        let s = owner.store_guard()?;
        self.mysql_live(&owner, &s)?;
        let data = self.data.lock().map_err(|_| denied())?;
        self.mysql_pair(&s, if data.is_some() { "ready" } else { "reading" })
    }

    fn mysql_live(&self, owner: &OrchestrationService, s: &OrchestrationStore) -> Result<()> {
        let review = &self.approval;
        if !owner
            .worker_sessions
            .find(&review.access.dispatch)?
            .is_some_and(|active| std::ptr::eq(active.as_ref(), self))
            || review.resource.scope() != review.access.scope
        {
            return Err(denied());
        }
        review.verify(owner, s)
    }

    // The main-window command is the only path that can install the
    // control witness. Do not set the stop token if the transaction fails.
    pub(super) fn owner_cancel_mysql(
        &self,
        owner: &OrchestrationService,
        endpoint: &str,
        vault: u64,
    ) -> Result<&'static str> {
        let review = &self.approval;
        review.while_current(|| {
            let (next, seq) = owner.commit_admitted(endpoint, vault, |s| {
                self.mysql_live(owner, s)?;
                let ready = self.data.lock().map_err(|_| denied())?.is_some();
                self.mysql_pair(s, if ready { "ready" } else { "reading" })?;
                let next = if ready { "revoked" } else { "cancelling" };
                Ok((next, self.transition(s, next)?))
            })?;
            if next == "cancelling" {
                self.mysql_witness
                    .owner_cancelled
                    .set(seq)
                    .map_err(|_| denied())?;
            }
            self.cancel();
            Ok(next)
        })
    }
}

// Admit one *nonblocking* effect while the same live store and Vault
// authority are held. Never keep a synchronous lock across an await.
#[cfg(target_os = "linux")]
pub(super) fn permit<T>(review: &Review, phase: Phase, effect: impl FnOnce() -> T) -> Result<T> {
    review.while_current(|| {
        let owner = review.owner.upgrade().ok_or_else(denied)?;
        let s = owner.store_guard()?;
        let active = owner
            .worker_sessions
            .find(&review.access.dispatch)?
            .ok_or_else(denied)?;
        if !std::ptr::eq(active.approval.as_ref(), review) {
            return Err(denied());
        }
        active.mysql_live(&owner, &s)?;
        active.mysql_pair(
            &s,
            if phase == Phase::Read {
                "reading"
            } else {
                "cancelling"
            },
        )?;
        let _vault = owner.authority_guard(review.access.scope.command(), review.access.vault)?;
        if !active.mysql_witness.live(active.expires)
            || active.stop.is_cancelled() != (phase == Phase::Control)
        {
            return Err(denied());
        }
        Ok(effect())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn r3025_mysql_elapsed_deadline_and_observed_expiry_never_rearm() {
        let ended = Witnesses::new(Scope::MysqlColumns, 0);
        assert!(!ended.live(now_ms() + 90000));
        let observed = Witnesses::new(Scope::MysqlIndexes, 90000);
        assert!(observed.live(now_ms() + 90000));
        assert!(!observed.live(now_ms()));
        assert!(!observed.live(now_ms() + 90000));
    }
}
