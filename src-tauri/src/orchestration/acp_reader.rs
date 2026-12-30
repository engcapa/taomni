//! Read and bind one physical ACP stream. A clean EOF is distinct from
//! malformed or truncated messages and a deliberate stop.
use super::*;

pub(super) fn start(
    plan: &AcpLaunchPlan,
    stdout: tokio::process::ChildStdout,
    text_only: bool,
    r_shared: Arc<StdMutex<SharedAcp>>,
    r_events: broadcast::Sender<AdapterEventEnvelope>,
    r_writer: mpsc::UnboundedSender<AcpWrite>,
    reader_stopped: Arc<AtomicBool>,
) -> tokio::task::JoinHandle<()> {
    let epoch = plan.attempt_epoch;
    let gen_id = plan.context_generation;
    let v2 = plan.requested_version == AcpProtocolVersion::V2;
    tokio::spawn(async move {
        let mut clean_eof = false;
        let mut reader = BufReader::new(stdout);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match read_bounded_line(&mut reader, &mut buf, MAX_STDOUT_LINE_BYTES).await {
                Ok(LineRead::Eof) => {
                    clean_eof = true;
                    break;
                }
                Ok(LineRead::Truncated) | Err(_) => break,
                Ok(LineRead::Line) => {
                    let val = if v2 {
                        #[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
                        if text_only && !output_wire::unique(&buf) {
                            break;
                        }
                        // Do not resume after a protocol or framing error.
                        let Ok(value) = serde_json::from_slice::<Value>(&buf) else {
                            break;
                        };
                        value
                    } else {
                        let line = String::from_utf8_lossy(&buf);
                        let Ok(value) = serde_json::from_str::<Value>(line.trim()) else {
                            continue;
                        };
                        value
                    };
                    let has_id = val.get("id").is_some_and(|v| !v.is_null());
                    let method = val.get("method").and_then(Value::as_str);
                    if v2 && val["jsonrpc"] != "2.0" {
                        break;
                    }
                    #[cfg(target_os = "linux")]
                    if v2
                        && has_id
                        && method.is_some()
                        && r_shared
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .v2
                            .protecting_background()
                    {
                        // No permission or new client-side operation can
                        // be introduced through a background-only recovery.
                        break;
                    }
                    if v2 && !has_id && method == Some("session/update") {
                        let mut st = r_shared.lock().unwrap_or_else(|e| e.into_inner());
                        let bound = st.session_id.clone();
                        if st.v2.observe(&val["params"], bound.as_deref()).is_err() {
                            break;
                        }
                        st.v2_events(&r_events, epoch, gen_id, false);
                        continue;
                    }
                    if v2 && !has_id && method == Some("$/cancel_request") {
                        let request = &val["params"]["requestId"];
                        let mut st = r_shared.lock().unwrap_or_else(|e| e.into_inner());
                        let before = st.pending_permissions.len();
                        st.pending_permissions
                            .retain(|_, (p, _)| p.raw_request_id != *request);
                        if before != st.pending_permissions.len() {
                            let _=r_writer.send(json!({"jsonrpc":"2.0","id":request,"error":{"code":-32800,"message":"Cancelled"}}).to_string().into());
                        }
                        continue;
                    }
                    if let Some(session) = val.pointer("/params/sessionId").and_then(Value::as_str)
                    {
                        let st = r_shared.lock().unwrap_or_else(|e| e.into_inner());
                        if st.session_id.as_deref() != Some(session) {
                            if has_id {
                                let _=r_writer.send(json!({"jsonrpc":"2.0","id":val["id"],"error":{"code":-32602,"message":"session mismatch"}}).to_string().into());
                            }
                            continue;
                        }
                    }
                    match (has_id, method) {
                        (true, None) => {
                            if let Some(id) = val.get("id").and_then(Value::as_u64) {
                                let mut st = r_shared.lock().unwrap_or_else(|e| e.into_inner());
                                let tx = st.pending_rpc.remove(&id);
                                if let Some(tx) = tx {
                                    let res = if let Some(err) = val.get("error") {
                                        Err(err.to_string())
                                    } else {
                                        Ok(val.get("result").cloned().unwrap_or(Value::Null))
                                    };
                                    if v2 && res.is_ok() {
                                        if st.v2.closing(id) && !st.pending_permissions.is_empty() {
                                            let _ = tx.send(Err("unresolved permissions".into()));
                                            continue;
                                        }
                                        match st.v2.complete_open(id, &val["result"]) {
                                            Ok(Some(sid)) => {
                                                st.session_id = Some(sid);
                                                st.v2_events(&r_events, epoch, gen_id, false);
                                            }
                                            Ok(None) => {}
                                            Err(_) => {
                                                let _ =
                                                    tx.send(Err("unsynchronized session".into()));
                                                continue;
                                            }
                                        }
                                    }
                                    let _ = tx.send(res);
                                }
                            }
                        }
                        (true, Some("session/request_permission")) if text_only => {
                            let _ = r_writer.send(
                                json!({"jsonrpc":"2.0","id":val["id"],
                                    "error":{"code":-32601,"message":"tools disabled"}})
                                .to_string()
                                .into(),
                            );
                        }
                        (true, Some("session/request_permission")) => {
                            let raw_id = val["id"].clone();
                            let id_str = raw_id
                                .as_str()
                                .map(ToOwned::to_owned)
                                .unwrap_or_else(|| raw_id.to_string());
                            let params = val.get("params").cloned().unwrap_or(json!({}));
                            let Some(options) = Options::parse(&params["options"]) else {
                                let _ = r_writer.send(json!({"jsonrpc":"2.0","id":raw_id,"error":{"code":-32602,"message":"invalid permission options"}}).to_string().into());
                                continue;
                            };
                            let (title, call) = if v2 {
                                let Some(binding) = v2::permission(&params) else {
                                    let _=r_writer.send(json!({"jsonrpc":"2.0","id":raw_id,"error":{"code":-32602,"message":"invalid permission subject"}}).to_string().into());
                                    continue;
                                };
                                binding
                            } else {
                                (
                                    params
                                        .pointer("/toolCall/title")
                                        .and_then(Value::as_str)
                                        .unwrap_or("acp_tool"),
                                    params
                                        .pointer("/toolCall/toolCallId")
                                        .and_then(Value::as_str)
                                        .unwrap_or_default(),
                                )
                            };
                            let tool_name = title.to_owned();
                            let call_id = Some(call.to_owned());
                            {
                                let mut st = r_shared.lock().unwrap_or_else(|e| e.into_inner());
                                if st
                                    .session_id
                                    .as_deref()
                                    .is_none_or(|sid| params["sessionId"].as_str() != Some(sid))
                                    || st.active_prompt.is_none()
                                    || (v2 && !st.v2.can_request())
                                    || call_id.as_deref().is_none_or(str::is_empty)
                                    || st
                                        .pending_permissions
                                        .values()
                                        .any(|(p, _)| p.raw_request_id == raw_id)
                                {
                                    let _ = r_writer.send(json!({"jsonrpc":"2.0","id":raw_id,"error":{"code":-32602,"message":"unbound or duplicate permission request"}}).to_string().into());
                                    continue;
                                }
                                let key = PermissionKey {
                                    actor_generation: gen_id,
                                    provider_request_id: id_str,
                                    session_ref: st.session_id.clone().unwrap_or_default(),
                                    turn_ref: st.active_prompt.map(|id| format!("acp-{id}")),
                                    tool_call_id: call_id,
                                };
                                // Numeric 7 and string "7" share the legacy
                                // display key. Never replace a pending RPC.
                                if st.pending_permissions.contains_key(&key) {
                                    let _=r_writer.send(json!({"jsonrpc":"2.0","id":raw_id,"error":{"code":-32602,"message":"ambiguous request"}}).to_string().into());
                                    continue;
                                }
                                st.pending_permissions.insert(
                                    key.clone(),
                                    (
                                        PendingPermission {
                                            key,
                                            raw_request_id: raw_id.clone(),
                                            tool_name: tool_name.clone(),
                                            tool_input: params,
                                        },
                                        options.clone(),
                                    ),
                                );
                            }
                            emit_acp(
                                &r_shared,
                                &r_events,
                                epoch,
                                gen_id,
                                AdapterEvent::RequiresAction {
                                    request_id: raw_id,
                                    tool_name,
                                    offered_options: options.ids(),
                                },
                            );
                        }
                        (true, Some(other)) => {
                            let err_resp = json!({
                                    "jsonrpc": "2.0",
                                    "id": val["id"],
                                    "error": { "code": -32601, "message": format!("unsupported ACP request {other}") }
                                })
                                .to_string();
                            let _ = r_writer.send(err_resp.into());
                        }
                        _ => {}
                    }
                }
            }
        }
        let mut st = r_shared.lock().unwrap_or_else(|e| e.into_inner());
        if clean_eof
            && !reader_stopped.load(Ordering::Acquire)
            && st.pending_rpc.is_empty()
            && st.pending_permissions.is_empty()
        {
            #[cfg(target_os = "linux")]
            st.v2.retain_running();
        }
        // Dropping pending senders marks delivery unknown on EOF.
        st.pending_rpc.clear();
        st.v2.disconnect();
        st.pending_permissions.clear();
        drop(st);
        if !reader_stopped.load(Ordering::Acquire) {
            emit_acp(
                &r_shared,
                &r_events,
                epoch,
                gen_id,
                AdapterEvent::Disconnected {
                    reason: "acp_transport_closed".into(),
                },
            );
        }
    })
}
