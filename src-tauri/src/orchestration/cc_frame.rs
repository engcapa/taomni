//! Claude Code `stream-json` stdout frame parsing and shared actor state (§5.1 / TASK-02).

use super::actor_io::{PendingPermission, PermissionKey};
use super::adapters::{AdapterEvent, AdapterEventEnvelope, LivenessState, ResumeOutcome};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex};
use tokio::sync::{broadcast, mpsc};

pub(super) struct WriterFrame {
    pub(super) payload: String,
    pub(super) ack: Option<tokio::sync::oneshot::Sender<Result<(), String>>>,
}

pub(super) struct SharedState {
    pub(super) session_id: Option<String>,
    pub(super) active_turn_id: Option<String>,
    pub(super) pending_permissions: HashMap<PermissionKey, PendingPermission>,
    pub(super) liveness: LivenessState,
    pub(super) exit_code: Option<i32>,
    pub(super) resume_mismatch: Option<ResumeOutcome>,
    pub(super) emitted_assistant_usage_in_turn: bool,
    pub(super) source_seq: u64,
}

impl SharedState {
    pub(super) fn new() -> Self {
        Self {
            session_id: None,
            active_turn_id: None,
            pending_permissions: HashMap::new(),
            liveness: LivenessState::Live,
            exit_code: None,
            resume_mismatch: None,
            emitted_assistant_usage_in_turn: false,
            source_seq: 0,
        }
    }

    fn next_seq(&mut self) -> u64 {
        self.source_seq += 1;
        self.source_seq
    }
}

pub(super) fn emit_envelope(
    shared: &Arc<StdMutex<SharedState>>,
    tx: &broadcast::Sender<AdapterEventEnvelope>,
    attempt_epoch: u64,
    context_generation: u64,
    event: AdapterEvent,
) {
    let env = {
        let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
        let seq = st.next_seq();
        AdapterEventEnvelope {
            attempt_epoch,
            context_generation,
            session_ref: st.session_id.clone().unwrap_or_default(),
            turn_ref: st.active_turn_id.clone(),
            source_seq: seq,
            event,
        }
    };
    let _ = tx.send(env);
}

pub(super) fn handle_stdout_frame(
    val: &Value,
    attempt_epoch: u64,
    context_generation: u64,
    expected_resume_id: Option<&str>,
    shared: &Arc<StdMutex<SharedState>>,
    events_tx: &broadcast::Sender<AdapterEventEnvelope>,
    control_tx: &mpsc::UnboundedSender<WriterFrame>,
) {
    let frame_type = val.get("type").and_then(Value::as_str).unwrap_or("");
    match frame_type {
        "system" => {
            if val.get("subtype").and_then(Value::as_str) == Some("init") {
                let sid = val
                    .get("session_id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let version = val
                    .get("claude_code_version")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
                    .to_string();
                let mismatch = {
                    let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                    if sid.trim().is_empty()
                        || expected_resume_id.is_some_and(|expected| sid != expected)
                        || st
                            .session_id
                            .as_deref()
                            .is_some_and(|current| sid != current)
                    {
                        st.resume_mismatch = Some(ResumeOutcome::ContextMissing);
                        true
                    } else {
                        st.session_id = Some(sid);
                        false
                    }
                };
                if !mismatch {
                    emit_envelope(
                        shared,
                        events_tx,
                        attempt_epoch,
                        context_generation,
                        AdapterEvent::Initialized {
                            provider: "claude-code".into(),
                            version,
                        },
                    );
                } else {
                    emit_envelope(
                        shared,
                        events_tx,
                        attempt_epoch,
                        context_generation,
                        AdapterEvent::Disconnected {
                            reason: "resume_session_id_mismatch".into(),
                        },
                    );
                }
            }
        }
        "user" => {
            let turn_id = {
                let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                st.emitted_assistant_usage_in_turn = false;
                st.active_turn_id
                    .clone()
                    .unwrap_or_else(|| format!("turn-{attempt_epoch}"))
            };
            emit_envelope(
                shared,
                events_tx,
                attempt_epoch,
                context_generation,
                AdapterEvent::PromptAccepted { turn_id },
            );
            emit_envelope(
                shared,
                events_tx,
                attempt_epoch,
                context_generation,
                AdapterEvent::ForegroundRunning,
            );
        }
        "control_request" => {
            let raw_id = val.get("request_id").cloned().unwrap_or(Value::Null);
            let id_str = raw_id
                .as_str()
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| raw_id.to_string());
            let req = val.get("request").unwrap_or(&Value::Null);
            let subtype = req.get("subtype").and_then(Value::as_str).unwrap_or("");
            if subtype == "can_use_tool" {
                let tool_name = req
                    .get("tool_name")
                    .or_else(|| req.get("tool"))
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
                    .to_string();
                let tool_call_id = req
                    .get("tool_use_id")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned);
                let tool_input = req.get("input").cloned().unwrap_or(json!({}));
                {
                    let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                    let key = PermissionKey {
                        actor_generation: context_generation,
                        provider_request_id: id_str,
                        session_ref: st.session_id.clone().unwrap_or_default(),
                        turn_ref: st.active_turn_id.clone(),
                        tool_call_id,
                    };
                    st.pending_permissions.insert(
                        key.clone(),
                        PendingPermission {
                            key,
                            raw_request_id: raw_id.clone(),
                            tool_name: tool_name.clone(),
                            tool_input,
                        },
                    );
                }
                emit_envelope(
                    shared,
                    events_tx,
                    attempt_epoch,
                    context_generation,
                    AdapterEvent::RequiresAction {
                        request_id: raw_id,
                        tool_name,
                        offered_options: vec!["allow_once".into(), "deny_once".into()],
                    },
                );
            } else {
                let err_resp = json!({
                    "type": "control_response",
                    "response": {
                        "subtype": "error",
                        "request_id": raw_id,
                        "error": format!("unsupported_control_request:{subtype}"),
                    }
                })
                .to_string();
                let _ = control_tx.send(WriterFrame {
                    payload: err_resp,
                    ack: None,
                });
            }
        }
        "assistant" => {
            if let Some(usage) = val.pointer("/message/usage") {
                let req_id = val
                    .get("requestId")
                    .or_else(|| val.get("request_id"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned);
                let msg_id = val
                    .pointer("/message/id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned);
                let model = val
                    .pointer("/message/model")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != "<synthetic>")
                    .map(ToOwned::to_owned);
                let native_turn = val
                    .get("turnId")
                    .or_else(|| val.get("turn_id"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned);
                if emit_usage(
                    shared,
                    events_tx,
                    attempt_epoch,
                    context_generation,
                    usage,
                    model,
                    req_id,
                    msg_id,
                    native_turn,
                ) {
                    shared
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .emitted_assistant_usage_in_turn = true;
                }
            }
            let summary = val
                .pointer("/message/content")
                .and_then(Value::as_array)
                .and_then(|arr| {
                    arr.iter()
                        .find_map(|item| item.get("text").and_then(Value::as_str))
                })
                .unwrap_or("")
                .chars()
                .take(240)
                .collect::<String>();
            if !summary.is_empty() {
                emit_envelope(
                    shared,
                    events_tx,
                    attempt_epoch,
                    context_generation,
                    AdapterEvent::ToolProgress { summary },
                );
            }
        }
        "result" => {
            let already_emitted = {
                let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                let prev = st.emitted_assistant_usage_in_turn;
                st.emitted_assistant_usage_in_turn = false;
                prev
            };
            // R5-07: `result.usage` is a cumulative turn summary; ONLY emit it if no per-request
            // `assistant` usage frames were observed during this turn (avoids double-counting!).
            if !already_emitted {
                if let Some(usage) = val.get("usage") {
                    let req_id = val
                        .get("requestId")
                        .or_else(|| val.get("request_id"))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(ToOwned::to_owned);
                    let model = val
                        .get("model")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && *s != "<synthetic>")
                        .map(ToOwned::to_owned);
                    let _ = emit_usage(
                        shared,
                        events_tx,
                        attempt_epoch,
                        context_generation,
                        usage,
                        model,
                        req_id,
                        None,
                        None,
                    );
                }
            }
            let is_error = val
                .get("is_error")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let subtype = val
                .get("subtype")
                .and_then(Value::as_str)
                .unwrap_or("error:missing_subtype");
            let error_field = val.get("error").and_then(Value::as_str).unwrap_or("");
            let result_text = val.get("result").and_then(Value::as_str).unwrap_or("");
            let stop_reason = if error_field == "authentication_failed"
                || (is_error
                    && (result_text.contains("Failed to authenticate")
                        || result_text.contains("OAuth session expired")))
            {
                let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                st.resume_mismatch = Some(ResumeOutcome::AuthenticationRequired);
                "authentication_failed".to_string()
            } else if is_error || subtype.starts_with("error") {
                if !error_field.is_empty() {
                    format!("error:{error_field}")
                } else {
                    format!("error:{subtype}")
                }
            } else {
                subtype.to_string()
            };
            {
                let mut st = shared.lock().unwrap_or_else(|e| e.into_inner());
                st.active_turn_id = None;
                st.pending_permissions.clear();
            }
            emit_envelope(
                shared,
                events_tx,
                attempt_epoch,
                context_generation,
                AdapterEvent::ForegroundEnded { stop_reason },
            );
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_usage(
    shared: &Arc<StdMutex<SharedState>>,
    events_tx: &broadcast::Sender<AdapterEventEnvelope>,
    attempt_epoch: u64,
    context_generation: u64,
    usage: &Value,
    model: Option<String>,
    provider_request_id: Option<String>,
    provider_message_id: Option<String>,
    native_turn_id: Option<String>,
) -> bool {
    let input = usage
        .get("input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cache_read = usage
        .get("cache_read_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let cache_write = usage
        .get("cache_creation_input_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let output = usage
        .get("output_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if input > 0 || cache_read > 0 || cache_write > 0 || output > 0 {
        emit_envelope(
            shared,
            events_tx,
            attempt_epoch,
            context_generation,
            AdapterEvent::UsageObserved {
                input,
                cache_read,
                cache_write,
                output,
                reasoning: 0,
                model,
                provider_request_id,
                provider_message_id,
                native_turn_id,
            },
        );
        return true;
    }
    false
}
