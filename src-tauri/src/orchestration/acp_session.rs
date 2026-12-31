use super::*;
impl AcpActor {
    pub(super) async fn initialize(
        &self,
        requested: AcpProtocolVersion,
    ) -> Result<AcpNegotiatedCapabilities, OrchestrationError> {
        let req_ver = match requested {
            AcpProtocolVersion::V1 => 1,
            AcpProtocolVersion::V2 => 2,
        };
        let info = json!({"name":"taomni-orch","version":env!("CARGO_PKG_VERSION")});
        let params = match requested {
            AcpProtocolVersion::V1 => {
                json!({"protocolVersion":1,"clientCapabilities":{},"clientInfo":info})
            }
            AcpProtocolVersion::V2 => json!({"protocolVersion":2,"capabilities":{},"info":info}),
        };
        let res = self.send_rpc("initialize", params).await?;
        let reported = res["protocolVersion"]
            .as_u64()
            .and_then(|x| u32::try_from(x).ok())
            .unwrap_or_default();
        let load = res
            .pointer("/agentCapabilities/loadSession")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let is_v2 = requested == AcpProtocolVersion::V2;
        if let Some(peer) = &self.peer_pin {
            peer.verify_info(&res)?;
        }
        let caps = negotiate_acp_capabilities(requested, reported, load, is_v2)?;
        {
            let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            if is_v2 {
                st.v2.stdio = v2::initialize(&res)?;
            }
            #[cfg(target_os = "linux")]
            if !is_v2 && !load {
                use sha2::{Digest, Sha256};
                // This nonce dies with this physical stdio connection.
                // Neither PID nor a repeated session ID can substitute it.
                let source = json!([
                    "taomni.resident.v1",
                    uuid::Uuid::new_v4().to_string(),
                    self.attempt_epoch,
                    self.context_generation,
                    res["agentInfo"]
                ]);
                st.resident_identity =
                    Some(hex::encode(Sha256::digest(source.to_string().as_bytes())));
            }
            st.capabilities = Some(caps.clone());
        }
        emit_acp(
            &self.shared,
            &self.events_tx,
            self.attempt_epoch,
            self.context_generation,
            AdapterEvent::Initialized {
                provider: format!("acp-{req_ver}"),
                version: res
                    .pointer(if is_v2 {
                        "/info/version"
                    } else {
                        "/agentInfo/version"
                    })
                    .and_then(Value::as_str)
                    .unwrap_or("1.0")
                    .into(),
            },
        );
        Ok(caps)
    }

    // The paired CLI completed session/new. Publish its actual session
    // before reviewing egress. No v1 turn is acknowledged until a valid
    // prompt response arrives on this connection.
    #[cfg(target_os = "linux")]
    pub(in crate::orchestration) fn publish_owner_session(&self, provider: &'static str) {
        emit_acp(
            &self.shared,
            &self.events_tx,
            self.attempt_epoch,
            self.context_generation,
            AdapterEvent::Initialized {
                provider: provider.into(),
                version: env!("CARGO_PKG_VERSION").into(),
            },
        );
    }

    /// Create a new session OR explicitly resume via `session/load` (v1) when supported.
    /// NEVER silently falls back to `session/new` when resume is requested without `loadSession`!
    pub async fn ensure_session(
        &self,
        resume_session_id: Option<&str>,
        cwd: &str,
    ) -> Result<(String, ResumeOutcome), OrchestrationError> {
        self.ensure_session_with_delegate(resume_session_id, cwd, None)
            .await
    }

    pub(in crate::orchestration) async fn ensure_session_with_delegate(
        &self,
        resume_session_id: Option<&str>,
        cwd: &str,
        delegate: Option<&crate::orchestration::delegate_server::Server>,
    ) -> Result<(String, ResumeOutcome), OrchestrationError> {
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        let private;
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        let cwd = if self.peer_pin.as_ref().is_some_and(|p| p.text_only()) {
            if resume_session_id.is_some() || delegate.is_some() {
                return Ok((String::new(), ResumeOutcome::Incompatible));
            }
            private = self.child.lock().await.cwd()?;
            &private
        } else {
            cwd
        };
        let servers = delegate
            .map(|s| s.acp_config())
            .into_iter()
            .collect::<Vec<_>>();
        let caps = self.negotiated().ok_or_else(|| {
            OrchestrationError::new(ErrorCode::Conflict, false, "orch.error.acpNotInitialized")
        })?;
        if resume_session_id.is_some_and(|id| id.trim().is_empty() || id != id.trim()) {
            return Err(OrchestrationError::new(
                ErrorCode::InvalidInput,
                false,
                "orch.error.acpNoSession",
            ));
        }
        if caps.version == AcpProtocolVersion::V2 {
            let mut servers = servers;
            if !servers.is_empty() {
                if !self
                    .shared
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .v2
                    .stdio
                {
                    return Ok((String::new(), ResumeOutcome::Incompatible));
                }
                for item in &mut servers {
                    item["type"] = json!("stdio");
                }
            }
            let (method, params) = if let Some(sid) = resume_session_id {
                if !caps.session_resume_v2 {
                    return Ok((String::new(), ResumeOutcome::Incompatible));
                }
                (
                    "session/resume",
                    json!({"sessionId":sid,"cwd":cwd,"mcpServers":servers,"replayFrom":{"type":"start"}}),
                )
            } else {
                ("session/new", json!({"cwd":cwd,"mcpServers":servers}))
            };
            self.send_rpc(method, params).await?;
            let st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            return Ok(match st.session_id.clone() {
                Some(id) => (id, ResumeOutcome::Resumed),
                None => (String::new(), ResumeOutcome::ContextMissing),
            });
        }
        if let Some(resume) = resume_session_id.map(str::trim).filter(|s| !s.is_empty()) {
            if !caps.load_session {
                return Ok((String::new(), ResumeOutcome::Incompatible));
            }
            let res = self
                .send_rpc(
                    "session/load",
                    json!({ "sessionId": resume, "cwd": cwd, "mcpServers": servers }),
                )
                .await;
            return match res {
                Ok(result) if result.get("sessionId").is_none_or(|id| id == resume) => {
                    self.shared
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .session_id = Some(resume.to_string());
                    Ok((resume.to_string(), ResumeOutcome::Resumed))
                }
                _ => Ok((String::new(), ResumeOutcome::ContextMissing)),
            };
        }
        let val = self
            .send_rpc("session/new", json!({ "cwd": cwd, "mcpServers": servers }))
            .await?;
        let sid = val
            .get("sessionId")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.acpMissingSessionId",
                )
            })?
            .to_string();
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .session_id = Some(sid.clone());
        Ok((sid, ResumeOutcome::Resumed))
    }
}
