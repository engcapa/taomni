//! Enforce authority before idempotency lookup. Worker assertions never grant authority.
use super::contract::{
    AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest, PrincipalRole,
};
use super::scheduler::store_err;
use super::store::OrchestrationStore;
use rusqlite::OptionalExtension;

impl OrchestrationStore {
    pub(crate) fn atomic<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T, OrchestrationError>,
    ) -> Result<T, OrchestrationError> {
        let slots = self.max_concurrent_slots;
        self.conn
            .execute_batch("BEGIN IMMEDIATE")
            .map_err(|e| store_err("begin", e))?;
        let result = f(self).and_then(|value| {
            self.conn
                .execute_batch("COMMIT")
                .map_err(|e| store_err("commit", e))?;
            Ok(value)
        });
        if result.is_err() {
            self.max_concurrent_slots = slots;
            if !self.conn.is_autocommit() {
                self.conn
                    .execute_batch("ROLLBACK")
                    .map_err(|e| store_err("rollback", e))?;
            }
        }
        result
    }
}

pub(crate) fn authorize(
    store: &OrchestrationStore,
    actor: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
) -> Result<(), OrchestrationError> {
    let denied =
        || OrchestrationError::new(ErrorCode::Unauthorized, false, "orch.error.roleDenied");
    let cmd = req.command.as_str();
    if !super::schema_export::COMMANDS.contains(&cmd) {
        return Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.unknownCommand",
        ));
    }
    match actor.role {
        PrincipalRole::Human if actor.channel.starts_with("desktop:") => {
            if matches!(
                cmd,
                "worker.claim"
                    | "worker.done"
                    | "question.ask"
                    | "mail.send"
                    | "mail.ack"
                    | "mail.check"
            ) {
                return Err(denied());
            }
            return Ok(());
        }
        PrincipalRole::Human
            if actor.channel.starts_with("mobile:") && actor.device_id.is_some() =>
        {
            if matches!(
                cmd,
                "events.since"
                    | "run.list"
                    | "task.list"
                    | "question.answer"
                    | "approval.decide"
                    | "worker.stop"
                    | "settings.get"
            ) {
                return Ok(());
            }
            return Err(denied());
        }
        PrincipalRole::Coordinator
            if cmd == "run.create" && actor.run_id.is_none() && actor.dispatch_id.is_none() =>
        {
            return Ok(());
        }
        PrincipalRole::Worker | PrincipalRole::Coordinator => {}
        _ => return Err(denied()),
    }
    let dispatch = actor.dispatch_id.as_deref().ok_or_else(denied)?;
    let run = actor.run_id.as_deref().ok_or_else(denied)?;
    let epoch = i64::try_from(actor.epoch.ok_or_else(denied)?).map_err(|_| denied())?;
    let bound: Option<String> = store
        .conn
        .query_row(
            "SELECT t.id FROM dispatches d JOIN tasks t ON d.id=t.active_dispatch_id AND d.task_id=t.id
         JOIN runs r ON t.run_id=r.id WHERE d.id=?1 AND t.run_id=?2 AND d.epoch=?3
         AND d.state='active' AND d.fenced_at IS NULL AND r.state='active'",
            rusqlite::params![dispatch, run, epoch],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| store_err("lease binding", e))?;
    let task = bound.ok_or_else(denied)?;
    let target = |key: &str| req.params.get(key).and_then(|s| s.as_str());
    match cmd {
        "settings.get" => Ok(()),
        "task.list" if target("runId").is_none_or(|r| r == run) => Ok(()),
        "task.progress" if target("taskId") == Some(task.as_str()) => Ok(()),
        "question.ask" if target("dispatchId") == Some(dispatch) => Ok(()),
        "worker.done"
            if target("dispatchId") == Some(dispatch)
                && target("taskId") == Some(task.as_str()) =>
        {
            Ok(())
        }
        "mail.send" if target("runId") == Some(run) => Ok(()),
        "mail.check" | "mail.ack"
            if target("mailboxId").is_some_and(|id| id == dispatch || id == task) =>
        {
            Ok(())
        }
        "task.create"
            if actor.role == PrincipalRole::Coordinator && target("runId") == Some(run) =>
        {
            Ok(())
        }
        "question.answer" | "gate.resolve" | "worker.stop" | "worker.abandon"
            if actor.role == PrincipalRole::Coordinator =>
        {
            Ok(())
        }
        "handoff.ack" => Ok(()),
        _ => Err(denied()),
    }
}
