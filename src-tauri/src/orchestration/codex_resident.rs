//! A Codex server request belongs to the original process, thread, active
//! turn and typed JSON-RPC id. A persisted decision cannot recreate it.
use super::*;
use std::collections::HashSet;
use uuid::Uuid;

pub(super) struct Connection {
    id: String,
    answered_or_pending: HashSet<String>,
}

impl Connection {
    pub(super) fn new() -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            answered_or_pending: HashSet::new(),
        }
    }
}

fn name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 512 && s.trim() == s && !s.chars().any(char::is_control)
}

fn label(id: &Value) -> Option<String> {
    match id {
        Value::String(s) if name(s) => Some(s.clone()),
        Value::Number(n) if n.is_i64() || n.is_u64() => Some(n.to_string()),
        _ => None,
    }
}

fn item(params: &Value) -> Option<&str> {
    let key = params
        .get("itemId")
        .or_else(|| params.get("callId"))?
        .as_str()?;
    if !name(key)
        || params
            .get("callId")
            .is_some_and(|v| v.as_str() != Some(key))
    {
        return None;
    }
    Some(key)
}

fn single_decision(params: &Value) -> bool {
    // Network approval can release multiple requests. A wider grant or
    // policy amendment needs its own user experience and grant, never a
    // fallback to this one-command or one-file decision.
    if [
        "additionalPermissions",
        "networkApprovalContext",
        "grantRoot",
        "proposedExecpolicyAmendment",
        "proposedNetworkPolicyAmendments",
    ]
    .iter()
    .any(|k| !params[*k].is_null())
    {
        return false;
    }
    match &params["availableDecisions"] {
        Value::Null => true,
        Value::Array(choices) => {
            choices.iter().any(|v| v == "accept") && choices.iter().any(|v| v == "decline")
        }
        _ => false,
    }
}

pub(super) fn resolved(state: &mut SharedCodex, params: &Value) -> Option<PermissionKey> {
    let turn = state.active_turn_id.as_deref()?;
    if state.thread_id.as_deref()? != params.get("threadId")?.as_str()?
        || params
            .get("turnId")
            .is_some_and(|t| t.as_str() != Some(turn))
    {
        return None;
    }
    let id = params.get("requestId")?;
    let key = state
        .pending_permissions
        .iter()
        .find(|(key, p)| key.turn_ref.as_deref() == Some(turn) && p.raw_request_id == *id)?
        .0
        .clone();
    state.pending_permissions.remove(&key)?;
    Some(key)
}

pub(super) fn register(
    state: &mut SharedCodex,
    generation: u64,
    id: &Value,
    method: &str,
    params: Value,
) -> Option<PermissionKey> {
    let number = label(id)?;
    let call = item(&params)?;
    let thread = state.thread_id.as_deref()?;
    let turn = state.active_turn_id.as_deref()?;
    if !single_decision(&params)
        || !name(thread)
        || !name(turn)
        || generation == 0
        || state.liveness != LivenessState::Live
        || params["threadId"] != thread
        || params["turnId"] != turn
        || !matches!(
            method,
            "item/commandExecution/requestApproval" | "item/fileChange/requestApproval"
        )
        || state.pending_permissions.len() >= 64
        || state.connection.answered_or_pending.len() >= 4096
        || !state.connection.answered_or_pending.insert(id.to_string())
    {
        return None;
    }
    let key = PermissionKey {
        actor_generation: generation,
        provider_request_id: number,
        session_ref: thread.to_owned(),
        turn_ref: Some(turn.to_owned()),
        tool_call_id: Some(call.to_owned()),
    };
    if state.pending_permissions.contains_key(&key) {
        return None;
    }
    state.pending_permissions.insert(
        key.clone(),
        PendingPermission {
            key: key.clone(),
            raw_request_id: id.clone(),
            tool_name: method.to_owned(),
            tool_input: params,
        },
    );
    Some(key)
}

fn stale() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::Conflict,
        false,
        "orch.error.permissionNotPending",
    )
}

fn current(state: &SharedCodex, generation: u64, request: &PendingPermission) -> bool {
    let key = &request.key;
    let Some(original) = state.pending_permissions.get(key) else {
        return false;
    };
    let params = &request.tool_input;
    state.liveness == LivenessState::Live
        && generation > 0
        && generation == key.actor_generation
        && original.key == *key
        && original.raw_request_id == request.raw_request_id
        && label(&request.raw_request_id).as_deref() == Some(key.provider_request_id.as_str())
        && state
            .connection
            .answered_or_pending
            .contains(&request.raw_request_id.to_string())
        && original.tool_name == request.tool_name
        && original.tool_input == request.tool_input
        && state.thread_id.as_deref() == Some(key.session_ref.as_str())
        && state.active_turn_id.is_some()
        && state.active_turn_id == key.turn_ref
        && params["threadId"] == key.session_ref
        && params["turnId"].as_str() == key.turn_ref.as_deref()
        && item(params).is_some()
        && item(params) == key.tool_call_id.as_deref()
}

fn response(request: &PendingPermission, allow: bool) -> String {
    let choice = if allow { "accept" } else { "decline" };
    json!({"jsonrpc":"2.0","id":request.raw_request_id,"result":{"decision":choice}}).to_string()
}

pub(super) type Guard = Box<dyn Fn() -> bool + Send + Sync>;

pub(super) async fn send(
    tx: &mpsc::UnboundedSender<OutboundFrame>,
    payload: String,
    guard: Option<Guard>,
) -> Result<(), OrchestrationError> {
    let lost = || {
        OrchestrationError::new(
            ErrorCode::EffectUnknown,
            false,
            "orch.error.codexWriterClosed",
        )
    };
    let (written, receipt) = oneshot::channel();
    tx.send(OutboundFrame {
        payload,
        written: Some(written),
        guard,
    })
    .map_err(|_| lost())?;
    tokio::time::timeout(Duration::from_secs(5), receipt)
        .await
        .map_err(|_| lost())?
        .map_err(|_| lost())
}

#[cfg(target_os = "linux")]
impl CodexActor {
    pub(in crate::orchestration) fn resident_identity(
        &self,
        request: &PendingPermission,
    ) -> Result<String, OrchestrationError> {
        if !self.transport_live() {
            return Err(stale());
        }
        let state = self.shared.lock().map_err(|_| stale())?;
        if !current(&state, self.context_generation, request) {
            return Err(stale());
        }
        Ok(state.connection.id.clone())
    }

    pub(in crate::orchestration) async fn answer_resident(
        self: &Arc<Self>,
        request: PendingPermission,
        original: String,
        allow: bool,
        permitted: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Result<(), OrchestrationError> {
        if self.resident_identity(&request)? != original {
            return Err(stale());
        }
        let key = request.key.clone();
        let payload = response(&request, allow);
        let weak = Arc::downgrade(self);
        let guard = Box::new(move || {
            let Some(actor) = weak.upgrade() else {
                return false;
            };
            if !actor.transport_live() || !permitted() {
                return false;
            }
            let Ok(state) = actor.shared.lock() else {
                return false;
            };
            !actor.stopped.load(Ordering::Acquire)
                && state.connection.id == original
                && current(&state, actor.context_generation, &request)
        });
        // A request stays pending through queueing and the final admission
        // before newline. The supervisor serializes competing deliveries.
        send(&self.control_tx, payload, Some(guard)).await?;
        self.shared
            .lock()
            .map_err(|_| stale())?
            .pending_permissions
            .remove(&key);
        Ok(())
    }
}

#[cfg(test)]
#[path = "codex_resident_tests.rs"]
mod tests;
