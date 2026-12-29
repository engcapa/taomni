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
        if matches!(method, "turn/completed" | "thread/tokenUsage/updated") {
            let thread = params.get("threadId").and_then(Value::as_str);
            let turn = params
                .pointer("/turn/id")
                .or_else(|| params.get("turnId"))
                .and_then(Value::as_str);
            if st.thread_id.is_none()
                || st.active_turn_id.is_none()
                || thread != st.thread_id.as_deref()
                || turn != st.active_turn_id.as_deref()
            {
                return;
            }
        }
    }
    match method {
        "serverRequest/resolved" => {
            let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
            let Some(key) = resident::resolved(&mut st, params) else {
                return;
            };
            let Some(item_id) = key.tool_call_id else {
                return;
            };
            let _ = events_tx.send(AdapterEventEnvelope {
                attempt_epoch: epoch,
                context_generation: gen_id,
                session_ref: key.session_ref,
                turn_ref: key.turn_ref,
                source_seq: st.next_seq(),
                event: AdapterEvent::CodexRequestCleared {
                    request_id: key.provider_request_id,
                    item_id,
                },
            });
        }
        "turn/completed" => {
            let status = params
                .pointer("/turn/status")
                .or_else(|| params.get("status"))
                .and_then(Value::as_str)
                .unwrap_or("error:missing_status")
                .to_string();
            // Clear the active turn atomically with emitting its end.
            let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
            let env = AdapterEventEnvelope {
                attempt_epoch: epoch,
                context_generation: gen_id,
                session_ref: st.thread_id.clone().unwrap_or_default(),
                turn_ref: st.active_turn_id.take(),
                source_seq: st.next_seq(),
                event: AdapterEvent::ForegroundEnded {
                    stop_reason: status,
                },
            };
            st.pending_permissions.clear();
            let _ = events_tx.send(env);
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
