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
        #[cfg(windows)]
        self.verify_database()?;
        let slots = self.max_concurrent_slots;
        self.conn
            .execute_batch("BEGIN IMMEDIATE")
            .map_err(|e| store_err("begin", e))?;
        let result = f(self).and_then(|value| {
            #[cfg(windows)]
            self.verify_database()?;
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
    if cmd == "domain.execute"
        && req.params["action"] == super::delegate_plan::STATUS
        && actor.audience != super::delegate_authority::AUDIENCE
    {
        return Err(denied());
    }
    if actor.audience == super::delegate_authority::AUDIENCE {
        super::delegate_authority::validate(store, actor, req, super::store::now_ms())?;
    }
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
                    | "handoff.ack"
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
    let caller = super::authority::resolve_bound_caller(store, actor)?;
    let dispatch = caller.dispatch_id.as_str();
    let run = caller.run_id.as_str();
    let task = caller.task_id;
    if actor.role == PrincipalRole::Coordinator {
        super::delegate_plan::authorize_coordinator(store, &task, actor, cmd)?;
    }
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
        "mail.send" if target("runId") == Some(run) => {
            super::authority::mail::verify_agent_kind(target("messageType").ok_or_else(denied)?)
        }
        "mail.check" | "mail.ack"
            if target("mailboxId").is_some_and(|id| id == dispatch || id == task) =>
        {
            super::authority::mail::verify_inbox(
                store,
                run,
                target("mailboxId").ok_or_else(denied)?,
            )
        }
        "task.create"
            if actor.role == PrincipalRole::Coordinator && target("runId") == Some(run) =>
        {
            Ok(())
        }
        "worker.stop" if actor.role == PrincipalRole::Coordinator => {
            let tid = target("taskId").ok_or_else(denied)?;
            super::authority::verify_actor_controls_task(store, actor, tid)
        }
        "worker.abandon" if actor.role == PrincipalRole::Coordinator => {
            let did = target("dispatchId").ok_or_else(denied)?;
            super::authority::verify_actor_controls_dispatch(store, actor, did)
        }
        "question.answer" if actor.role == PrincipalRole::Coordinator => {
            let qid = target("questionId").ok_or_else(denied)?;
            let did = target("dispatchId").ok_or_else(denied)?;
            super::authority::verify_actor_controls_question(store, actor, qid, did)
        }
        "gate.resolve" if actor.role == PrincipalRole::Coordinator => {
            let gid = target("gateId").ok_or_else(denied)?;
            super::authority::verify_actor_controls_gate(store, actor, gid)
        }
        "handoff.ack"
            if target("recipientThread").is_some_and(|id| id == dispatch || id == task) =>
        {
            super::authority::mail::verify_inbox(
                store,
                run,
                target("recipientThread").ok_or_else(denied)?,
            )
        }
        "domain.execute" => Ok(()),
        _ => Err(denied()),
    }
}
