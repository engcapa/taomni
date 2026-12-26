use super::*;

pub(super) fn handle_codex_notification(
    method: &str,
    params: &Value,
    shared: &Arc<StdMutex<SharedCodex>>,
    events_tx: &broadcast::Sender<AdapterEventEnvelope>,
    epoch: u64,
    gen_id: u64,
) {
    {
        let st = shared.lock().unwrap_or_else(|e| e.into_inner());
        if params["threadId"]
            .as_str()
            .is_some_and(|id| Some(id) != st.thread_id.as_deref())
            || params
                .pointer("/turn/id")
                .or_else(|| params.get("turnId"))
                .and_then(Value::as_str)
                .is_some_and(|id| Some(id) != st.active_turn_id.as_deref())
            || (method == "turn/completed" && st.active_turn_id.is_none())
        {
            return;
        }
    }
    match method {
        "turn/completed" => {
            let status = params
                .pointer("/turn/status")
                .or_else(|| params.get("status"))
                .and_then(Value::as_str)
                .unwrap_or("error:missing_status")
                .to_string();
            {
                let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                st.active_turn_id = None;
                st.pending_permissions.clear();
            }
            emit_codex(
                shared,
                events_tx,
                epoch,
                gen_id,
                AdapterEvent::ForegroundEnded {
                    stop_reason: status,
                },
            );
        }
        "thread/tokenUsage/updated" => {
            if let Some(u) = params
                .pointer("/tokenUsage/last")
                .or_else(|| params.get("usage"))
            {
                let input = u
                    .get("inputTokens")
                    .or_else(|| u.get("input_tokens"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let cached = u
                    .get("cachedInputTokens")
                    .or_else(|| u.get("cached_input_tokens"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let output = u
                    .get("outputTokens")
                    .or_else(|| u.get("output_tokens"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let reasoning = u
                    .get("reasoningOutputTokens")
                    .or_else(|| u.get("reasoning_output_tokens"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let provider_request_id = params
                    .get("responseId")
                    .or_else(|| params.get("response_id"))
                    .or_else(|| params.get("requestId"))
                    .or_else(|| params.get("request_id"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned);
                let native_turn_id = params
                    .get("turnId")
                    .or_else(|| params.get("turn_id"))
                    .or_else(|| params.pointer("/turn/id"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned);
                let model = params
                    .get("model")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned);
                emit_codex(
                    shared,
                    events_tx,
                    epoch,
                    gen_id,
                    AdapterEvent::UsageObserved {
                        input: input.saturating_sub(cached),
                        cache_read: cached,
                        cache_write: 0,
                        output,
                        reasoning,
                        model,
                        provider_request_id,
                        provider_message_id: None,
                        native_turn_id,
                    },
                );
            }
        }
        _ => {}
    }
}
