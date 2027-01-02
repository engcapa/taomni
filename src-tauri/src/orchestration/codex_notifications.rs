use super::*;
use crate::orchestration::usage_codex::Channels;

// A response and its request may have different IDs. Check each spelling
// before preferring the response. Never turn contradictory IDs into an
// anonymous sequence-based charge.
fn usage_observation(params: &Value) -> Option<(Channels, Option<String>)> {
    let mut selected = None;
    for (camel, snake) in [("responseId", "response_id"), ("requestId", "request_id")] {
        let (a, b) = (params.get(camel), params.get(snake));
        if a.zip(b).is_some_and(|(first, second)| first != second) {
            return None;
        }
        selected = selected.or(a.or(b).filter(|id| !id.is_null()));
    }
    let id = match selected {
        Some(value) => {
            let id = value.as_str()?;
            if id.is_empty() || id.trim() != id || id.chars().any(char::is_control) {
                return None;
            }
            Some(id.to_owned())
        }
        None => None,
    };
    // Only last and the legacy usage describe this observation. Total is
    // cumulative. Compare all normalized channels, not just the grand total.
    let mut channels = None;
    for data in [params.pointer("/tokenUsage/last"), params.get("usage")]
        .into_iter()
        .flatten()
    {
        let sample = Channels::parse(data)?;
        if channels
            .replace(sample)
            .is_some_and(|other| other != sample)
        {
            return None;
        }
    }
    Some((channels?, id))
}

pub(super) fn handle_codex_notification(
    method: &str,
    params: &Value,
    shared: &Arc<StdMutex<SharedCodex>>,
    events_tx: &broadcast::Sender<AdapterEventEnvelope>,
    epoch: u64,
    gen_id: u64,
) {
    let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
    if matches!(method, "turn/completed" | "thread/tokenUsage/updated") {
        let (Some(thread), Some(active)) = (st.thread_id.as_deref(), st.active_turn_id.as_deref())
        else {
            return;
        };
        if identity::turn(params) != Some(active) || !identity::matches(params, thread, active) {
            return;
        }
    }
    match method {
        "serverRequest/resolved" => {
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
            if let (Some(nested), Some(flat)) =
                (params.pointer("/turn/status"), params.get("status"))
                && nested != flat
            {
                return;
            }
            let status = params
                .pointer("/turn/status")
                .or_else(|| params.get("status"))
                .and_then(Value::as_str)
                .unwrap_or("error:missing_status")
                .to_string();
            // Clear the active turn atomically with emitting its end.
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
            if let Some((usage, provider_request_id)) = usage_observation(params) {
                let native_turn_id = st.active_turn_id.clone();
                let model = params
                    .get("model")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned);
                emit_locked(
                    &mut st,
                    events_tx,
                    epoch,
                    gen_id,
                    AdapterEvent::UsageObserved {
                        input: usage.input,
                        cache_read: usage.read,
                        cache_write: usage.write,
                        output: usage.output,
                        reasoning: usage.reasoning,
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
