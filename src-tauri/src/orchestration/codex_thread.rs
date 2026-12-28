//! The same capability-scoped MCP configuration applies to start and resume.
use super::*;

impl CodexActor {
    /// Start a new thread OR explicitly resume an existing thread.
    /// NEVER silently falls back to `thread/start` on `thread/resume` failure (§5.1).
    pub async fn start_or_resume_thread(
        &self,
        resume_thread_id: Option<&str>,
        cwd: &str,
        approval_policy: &str,
        sandbox: &str,
    ) -> Result<(String, ResumeOutcome), OrchestrationError> {
        self.open_thread(resume_thread_id, cwd, approval_policy, sandbox, None)
            .await
    }

    pub(in crate::orchestration) async fn open_thread(
        &self,
        resume_thread_id: Option<&str>,
        cwd: &str,
        approval_policy: &str,
        sandbox: &str,
        delegate: Option<&crate::orchestration::delegate_server::Server>,
    ) -> Result<(String, ResumeOutcome), OrchestrationError> {
        let mut params = json!({"cwd":cwd,"approvalPolicy":approval_policy,"sandbox":sandbox});
        if let Some(ref model) = self.model {
            params["model"] = json!(model);
        }
        if let Some(server) = delegate {
            params["config"] = server.codex_config();
        }
        if resume_thread_id.is_some_and(|s| s.trim().is_empty() || s != s.trim()) {
            return Ok((String::new(), ResumeOutcome::ContextMissing));
        }
        if let Some(resume) = resume_thread_id {
            params["threadId"] = json!(resume);
            let res = self.send_rpc("thread/resume", params).await;
            return match res {
                Ok(val) => {
                    let tid = val
                        .pointer("/thread/id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    if tid != resume {
                        return Ok((String::new(), ResumeOutcome::ContextMissing));
                    }
                    self.shared
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .thread_id = Some(tid.clone());
                    Ok((tid, ResumeOutcome::Resumed))
                }
                Err(_) => Ok((String::new(), ResumeOutcome::ContextMissing)),
            };
        }
        let val = self.send_rpc("thread/start", params).await?;
        let tid = val
            .pointer("/thread/id")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    "orch.error.codexMissingThreadId",
                )
            })?
            .to_string();
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .thread_id = Some(tid.clone());
        Ok((tid, ResumeOutcome::Resumed))
    }
}
