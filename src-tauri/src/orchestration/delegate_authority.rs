//! The stdio delegate server is a single-purpose client. It receives a
//! separate short-lived audience and never needs a general CLI credential.
use super::{
    contract::{
        AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest, PrincipalRole,
    },
    ipc::ProxyLease,
    store::{OrchestrationStore, now_ms},
    supervisor::OrchestrationSupervisor,
    supervisor_lease::PublishedLease,
};
use serde_json::{Value, json};

#[path = "delegate_status.rs"]
pub(super) mod status;

pub(super) const AUDIENCE: &str = "taomni.orchestration.delegate.v1";
type Result<T> = std::result::Result<T, OrchestrationError>;

fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.delegateTaskRoleDenied",
    )
}

pub(super) fn supports_agent(agent: &str) -> bool {
    matches!(agent, "Claude Code" | "Codex" | "ACP · Gemini" | "acp-v2")
}

pub(super) fn enabled(managed: bool, role: &str, agent: &str, scope: &str) -> bool {
    cfg!(target_os = "linux")
        && managed
        && role == "coordinator"
        && supports_agent(agent)
        && serde_json::from_str::<Vec<String>>(scope).is_ok_and(|actions| {
            if actions.iter().any(|a| a == super::delegate_plan::STATUS) {
                return super::delegate_plan::status_scope(&actions);
            }
            ["worktree:read", "delegate.task"]
                .iter()
                .all(|action| actions.iter().any(|s| s == action))
                && !actions
                    .iter()
                    .any(|s| matches!(s.as_str(), "model.request" | "pty.review"))
        })
}

pub(super) fn publish(
    runtime: &OrchestrationSupervisor,
    lease: &ProxyLease,
    agent: &str,
    scope: &str,
) -> Result<PublishedLease> {
    let dispatch = lease.dispatch_id.as_deref().ok_or_else(denied)?;
    let base = &runtime.config.worktree_base_dir;
    if lease.role != PrincipalRole::Coordinator
        || !enabled(runtime.managed, "coordinator", agent, scope)
    {
        return PublishedLease::publish(base, dispatch, &lease.token);
    }
    if !super::supervisor_actors::managed_cli(&runtime.config).is_some_and(|cli| {
        cli.is_absolute()
            && cli.to_str().is_some()
            && cli.is_file()
            && cli.canonicalize().is_ok_and(|path| path == cli)
    }) || base.to_str().is_none()
    {
        return Err(denied());
    }
    let service = &runtime.service;
    let now = now_ms();
    let source = service.leases.verify(
        &lease.token,
        service.generation(),
        service.instance_id(),
        "cli",
        Some(lease.epoch),
        now,
    )?;
    if source.subject != lease.principal
        || source.epoch != Some(lease.epoch)
        || source.role != PrincipalRole::Coordinator
        || source.dispatch_id != lease.dispatch_id
        || source.run_id != lease.run_id
        || source.run_id.is_none()
    {
        return Err(denied());
    }
    let mut child = service.leases.issue_delegate(lease, now)?;
    let result = PublishedLease::publish_pair(base, dispatch, &lease.token, Some(&child.token));
    zeroize::Zeroize::zeroize(&mut child.token);
    result
}

// Require the exact request shape used by the paired internal client. This
// validation also runs before receipt lookup, including idempotent retries.
pub(super) fn validate(
    store: &OrchestrationStore,
    actor: &AuthenticatedPrincipal,
    request: &OrchestrationRequest,
    now: i64,
) -> Result<()> {
    if !cfg!(target_os = "linux")
        || actor.audience != AUDIENCE
        || actor.channel != "local-ipc"
        || actor.role != PrincipalRole::Coordinator
        || request.command != "domain.execute"
        || request.request_id.len() != 64
        || !request
            .request_id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err(denied());
    }
    let caller = super::authority::resolve_bound_caller(store, actor)?;
    if actor.subject != format!("coordinator:{}", caller.task_id) {
        return Err(denied());
    }
    super::grant_lineage::dispatch_binding(store, &caller.run_id, &caller.dispatch_id, now)?;
    let (agent,scope):(String,String)=store.conn.query_row(
        "SELECT t.agent_id,t.requested_scope_json FROM tasks t JOIN dispatches d ON t.active_dispatch_id=d.id
         WHERE t.id=?1 AND d.id=?2 AND d.agent_id=t.agent_id AND d.slot_held=1 AND t.role='coordinator'
           AND t.state='running' AND (t.parent_task_id IS NULL OR
              (t.depth=1 AND json_extract(t.spec_json,'$.subCoordinator')=1))",
        rusqlite::params![caller.task_id,caller.dispatch_id],|row|Ok((row.get(0)?,row.get(1)?))
    ).map_err(|_|denied())?;
    if !enabled(true, &caller.task_role, &agent, &scope) {
        return Err(denied());
    }
    super::acp_peer::check_claim(store, &caller.task_id, &agent)?;
    if super::delegate_plan::subplan::nested(store, &caller.task_id)? {
        super::delegate_plan::subplan::verify(store, &caller.task_id, now)?;
    }
    let reporting = request.params["action"] == super::delegate_plan::STATUS;
    let status = serde_json::from_str::<Vec<String>>(&scope)
        .is_ok_and(|v| super::delegate_plan::status_scope(&v));
    if status {
        super::delegate_plan::check_status(store, &caller.task_id)?;
    }
    if reporting {
        if !status {
            return Err(denied());
        }
        return status::shape(request, &caller);
    }
    let title = request.params["title"]
        .as_str()
        .filter(|s| {
            !s.trim().is_empty() && s.chars().count() <= 512 && !s.chars().any(char::is_control)
        })
        .ok_or_else(denied)?;
    if status && title.trim() != title {
        return Err(denied());
    }
    let expected = creation(&caller, &agent, title);
    if request.params != expected {
        return Err(denied());
    }
    Ok(())
}

fn creation(caller: &super::authority::BoundCaller, agent: &str, title: &str) -> Value {
    json!({
        "action":"delegate.task","runId":caller.run_id,"parentTaskId":caller.task_id,
        "agentId":agent,"title":title,"requestedScope":["worktree:read"],
        "spec":{"objective":title},"strictBudget":true
    })
}

pub(super) fn bind_peer(
    actor: &AuthenticatedPrincipal,
    agent: &str,
    spec: &mut Value,
) -> Result<()> {
    if actor.audience == AUDIENCE && agent == "acp-v2" {
        spec.as_object_mut().ok_or_else(denied)?.insert(
            "acpPeerRef".into(),
            json!(super::acp_peer::Pin::configured()?.binding()),
        );
    }
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
#[path = "delegate_authority_tests.rs"]
mod tests;
