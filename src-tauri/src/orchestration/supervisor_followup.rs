//! A queued personal offline prompt cannot be converted to a generic
//! RESUME instruction, a fresh worker or a mailbox answer.
use super::{ClaimedDispatch, OrchestrationError, OrchestrationSupervisor, Path, WorkerActor};

impl WorkerActor {
    pub(crate) async fn submit_followup(
        &self,
        runtime: &OrchestrationSupervisor,
        claim: &ClaimedDispatch,
        lease: &Path,
        text: &str,
    ) -> Result<(), OrchestrationError> {
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        if let Self::Acp(actor) = self
            && actor.is_offline_text()
        {
            // Preserve genuine mailbox answers that have no personal follow-up.
            // Once this dispatch has a protected conversation it cannot mix
            // ordinary inputs or fall back on a generic resume prompt.
            let conversation: bool = runtime
                .service
                .store_guard()?
                .conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM audit_log WHERE policy='acp.text.follow.v1'
                  AND instr(operation_id,'acp.text.follow.v1.'||?1||'.')=1)",
                    [&claim.dispatch_id],
                    |r| r.get(0),
                )
                .map_err(|_| super::super::provider_private::unavailable())?;
            if cfg!(target_os = "linux") || conversation || !text.starts_with("ANSWER:") {
                return actor.submit_offline(runtime, claim, lease, text).await;
            }
        }
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        let _ = (runtime, claim, lease);
        match self {
            Self::Claude(a) => a.submit_prompt(text).await.map(|_| ()),
            Self::Codex(a) => a.start_turn(text).await.map(|_| ()),
            Self::Acp(a) => a.submit_supervised_prompt(text).await,
            #[cfg(target_os = "linux")]
            Self::Pty(_) => Err(super::super::pty_catalog::denied()),
        }
    }
}

impl OrchestrationSupervisor {
    /// Transition wake rows `delivering` -> `delivered` (confirmed) OR `delivery_unknown` (R3-07).
    pub(in crate::orchestration) fn finalize_wake_delivery(
        &self,
        wake_ids: &[String],
        final_status: &str,
    ) {
        if wake_ids.is_empty() {
            return;
        }
        let _ = self.service.commit(|s| {
            for wid in wake_ids {
                s.conn
                    .execute(
                        "UPDATE question_wakes SET status = ?2 WHERE id = ?1 AND status = 'delivering'",
                        rusqlite::params![wid, final_status],
                    )
                    .map_err(|e| super::super::scheduler::store_err("finalize wake delivery", e))?;
            }
            Ok(())
        });
    }
}
