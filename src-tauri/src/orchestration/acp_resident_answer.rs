//! An absent replay capability permits only the responder that is still
//! waiting on this exact live stream. No new process, load or prompt.
use super::*;

fn stale() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::Conflict,
        false,
        "orch.error.permissionNotPending",
    )
}

fn resident(caps: &AcpNegotiatedCapabilities) -> bool {
    caps.version == AcpProtocolVersion::V1
        && !caps.load_session
        && !caps.session_resume_v2
        && caps.resume_strategy == "resident_only"
}

fn check<'a>(
    shared: &'a SharedAcp,
    generation: u64,
    request: &PendingPermission,
) -> Result<(&'a str, &'a Options), OrchestrationError> {
    let key = &request.key;
    let prompt = shared.active_prompt.ok_or_else(stale)?;
    let (current, options) = shared.pending_permissions.get(key).ok_or_else(stale)?;
    let identity = shared.resident_identity.as_deref().ok_or_else(stale)?;
    let native_id = match &request.raw_request_id {
        Value::String(id) if !id.is_empty() => id.clone(),
        Value::Number(n) if n.is_i64() || n.is_u64() => n.to_string(),
        _ => return Err(stale()),
    };
    if !shared.capabilities.as_ref().is_some_and(resident)
        || key.actor_generation != generation
        || generation == 0
        || key.turn_ref.as_deref() != Some(format!("acp-{prompt}").as_str())
        || shared
            .pending_rpc
            .get(&prompt)
            .is_none_or(|tx| tx.is_closed())
        || key.session_ref.is_empty()
        || shared.session_id.as_ref() != Some(&key.session_ref)
        || current.key != *key
        || current.raw_request_id != request.raw_request_id
        || current.tool_name != request.tool_name
        || current.tool_input != request.tool_input
        || request.tool_input["sessionId"].as_str() != Some(key.session_ref.as_str())
        || key.tool_call_id.as_deref().is_none_or(str::is_empty)
        || request.tool_input["toolCall"]["toolCallId"].as_str() != key.tool_call_id.as_deref()
        || key.provider_request_id != native_id
    {
        return Err(stale());
    }
    Ok((identity, options))
}

fn answer(
    request: &PendingPermission,
    options: &Options,
    allow: bool,
) -> Result<String, OrchestrationError> {
    let outcome = match options.once(allow) {
        Some(id) => json!({"outcome":"selected","optionId":id}),
        None if !allow => json!({"outcome":"cancelled"}),
        None => return Err(stale()),
    };
    Ok(
        json!({"jsonrpc":"2.0","id":request.raw_request_id,"result":{"outcome":outcome}})
            .to_string(),
    )
}

impl AcpActor {
    pub(in crate::orchestration) fn resident_only(&self) -> bool {
        self.negotiated().as_ref().is_some_and(resident)
    }

    pub(in crate::orchestration) fn resident_identity(
        &self,
        request: &PendingPermission,
    ) -> Result<String, OrchestrationError> {
        if !self.transport_live() {
            return Err(stale());
        }
        let state = self.shared.lock().map_err(|_| stale())?;
        let (identity, _) = check(&state, self.context_generation, request)?;
        Ok(identity.to_owned())
    }

    pub(in crate::orchestration) async fn answer_resident(
        self: &Arc<Self>,
        request: PendingPermission,
        original: String,
        allow: bool,
        permitted: impl FnOnce() -> bool + Send + 'static,
    ) -> Result<(), OrchestrationError> {
        let payload = {
            let state = self.shared.lock().map_err(|_| stale())?;
            let (identity, options) = check(&state, self.context_generation, &request)?;
            if identity != original {
                return Err(stale());
            }
            answer(&request, options, allow)?
        };
        let active = Arc::new(AtomicBool::new(true));
        let _disarm =
            scopeguard::guard(active.clone(), |flag| flag.store(false, Ordering::Release));
        let weak = Arc::downgrade(self);
        let send = Box::new(move || {
            let Some(actor) = weak.upgrade() else {
                return false;
            };
            if !active.load(Ordering::Acquire) || !actor.transport_live() || !permitted() {
                return false;
            }
            let Ok(mut state) = actor.shared.lock() else {
                return false;
            };
            if !active.load(Ordering::Acquire)
                || actor.stopped.load(Ordering::Acquire)
                || !check(&state, actor.context_generation, &request)
                    .is_ok_and(|(id, _)| id == original)
            {
                return false;
            }
            // Remove only at the final writer boundary. The reader cannot
            // recycle the key while an earlier answer is merely queued.
            state.pending_permissions.remove(&request.key).is_some()
        });
        self.write_admitted("permission", payload, Some(send), None)
            .await
    }
}

#[cfg(test)]
#[path = "acp_resident_answer_tests.rs"]
mod tests;
