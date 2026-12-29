//! Linux managed Claude Code permission replies. Never synthesize tool
//! results or updated input. A cancellation from the peer wins over any
//! answer that is still waiting to enter the original pipe.
use super::*;

fn stale() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::Conflict,
        false,
        "orch.error.permissionNotPending",
    )
}

fn uncertain() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::EffectUnknown,
        false,
        "orch.error.ccControlWriteFailed",
    )
}

fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 512
        && value.trim() == value
        && !value.chars().any(char::is_control)
}

fn current(state: &SharedState, generation: u64, request: &PendingPermission) -> bool {
    let key = &request.key;
    let Some(held) = state.pending_permissions.get(key) else {
        return false;
    };
    state.liveness == LivenessState::Live
        && state.resume_mismatch.is_none()
        && key.actor_generation == generation
        && generation > 0
        && valid_id(&key.session_ref)
        && state.session_id.as_ref() == Some(&key.session_ref)
        && key.turn_ref.as_deref().is_some_and(valid_id)
        && state.active_turn_id == key.turn_ref
        && state.replayed_turn == key.turn_ref
        && valid_id(&key.provider_request_id)
        && request.raw_request_id.as_str() == Some(key.provider_request_id.as_str())
        && key.tool_call_id.as_deref().is_some_and(valid_id)
        && valid_id(&request.tool_name)
        && request.tool_name != "unknown"
        && request.tool_input.is_object()
        && held.key == *key
        && held.tool_name == request.tool_name
        && held.raw_request_id == request.raw_request_id
        && held.tool_input == request.tool_input
}

fn response(request: &PendingPermission, allow: bool) -> String {
    let answer = if allow {
        json!({"behavior":"allow","updatedInput":request.tool_input})
    } else {
        json!({"behavior":"deny","message":"denied by supervisor approval"})
    };
    json!({"type":"control_response","response":{
        "subtype":"success","request_id":request.raw_request_id,"response":answer
    }})
    .to_string()
}

impl CcActor {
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
        Ok(self.connection.clone())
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
        let payload = response(&request, allow);
        let key = request.key.clone();
        let weak = Arc::downgrade(self);
        let guard = Box::new(move || {
            let Some(actor) = weak.upgrade() else {
                return false;
            };
            if actor.connection != original || !actor.transport_live() || !permitted() {
                return false;
            }
            let Ok(state) = actor.shared.lock() else {
                return false;
            };
            !actor.stopped.load(Ordering::Acquire)
                && current(&state, actor.context_generation, &request)
        });
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.control_tx
            .send(WriterFrame {
                payload,
                ack: Some(tx),
                guard: Some(guard),
            })
            .map_err(|_| uncertain())?;
        match tokio::time::timeout(Duration::from_secs(5), rx).await {
            Ok(Ok(Ok(()))) => {
                self.shared
                    .lock()
                    .map_err(|_| uncertain())?
                    .pending_permissions
                    .remove(&key);
                Ok(())
            }
            _ => Err(uncertain()),
        }
    }
}

#[cfg(test)]
#[path = "cc_resident_tests.rs"]
mod tests;
