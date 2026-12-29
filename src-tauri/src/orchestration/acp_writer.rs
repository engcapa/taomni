//! A single transport writer. Per-entity controls recheck the live actor
//! after any earlier writes have drained.
use super::*;
use crate::orchestration::acp_document::WorkspacePrelude;

pub(super) struct AcpWrite {
    pub payload: String,
    #[cfg(target_os = "macos")]
    prelude: Option<WorkspacePrelude>,
    pub admitted: Option<Box<dyn FnOnce() -> bool + Send>>,
    pub flushed: Option<oneshot::Sender<bool>>,
}
impl From<String> for AcpWrite {
    fn from(payload: String) -> Self {
        Self {
            payload,
            #[cfg(target_os = "macos")]
            prelude: None,
            flushed: None,
            admitted: None,
        }
    }
}

pub(super) fn start(
    stdin: tokio::process::ChildStdin,
    mut writer_rx: mpsc::UnboundedReceiver<AcpWrite>,
    w_stopped: Arc<AtomicBool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut stdin = stdin;
        while let Some(frame) = writer_rx.recv().await {
            if w_stopped.load(Ordering::Acquire) || frame.payload.is_empty() {
                break;
            }
            let payload = zeroize::Zeroizing::new(frame.payload);
            if frame.admitted.is_some_and(|check| !check()) || w_stopped.load(Ordering::Acquire) {
                if let Some(flushed) = frame.flushed {
                    let _ = flushed.send(false);
                }
                continue;
            }
            #[cfg(target_os = "macos")]
            let prelude = frame.prelude.as_ref();
            #[cfg(not(target_os = "macos"))]
            let prelude = None;
            let ok = write_packet(&mut stdin, payload.as_bytes(), prelude, &w_stopped).await;
            if let Some(flushed) = frame.flushed {
                let _ = flushed.send(ok);
            }
            if !ok {
                break;
            }
        }
        let _ = stdin.shutdown().await;
    })
}

// A private prelude occupies the same queue slot as the first prompt.
// An interrupted write closes the pipe. The helper can deliver the prompt
// only after its terminating newline, including after a blocked pipe write.
async fn write_packet<W: tokio::io::AsyncWrite + Unpin>(
    stream: &mut W,
    payload: &[u8],
    prelude: Option<&WorkspacePrelude>,
    stopped: &AtomicBool,
) -> bool {
    if let Some(prelude) = prelude {
        for piece in [
            b"\0taomni.reviewed-workspace.v1\n".as_slice(),
            prelude.bytes.as_slice(),
            b"\n",
            payload,
            b"\n",
        ] {
            if !prelude.live.load(Ordering::Acquire)
                || stopped.load(Ordering::Acquire)
                || stream.write_all(piece).await.is_err()
            {
                return false;
            }
        }
    } else if stream.write_all(payload).await.is_err() || stream.write_all(b"\n").await.is_err() {
        return false;
    }
    stream.flush().await.is_ok()
}

#[cfg(test)]
#[path = "acp_workspace_writer_tests.rs"]
mod workspace_tests;

impl AcpActor {
    pub(super) async fn begin_packet(
        &self,
        method: &str,
        params: Value,
        admitted: Option<Box<dyn FnOnce() -> bool + Send>>,
        prelude: Option<WorkspacePrelude>,
    ) -> Result<(u64, oneshot::Receiver<Result<Value, String>>), OrchestrationError> {
        let id = self.next_id.fetch_add(1, Ordering::AcqRel);
        if let Some(prelude) = &prelude {
            let bytes = &prelude.bytes;
            if !prelude.live.load(Ordering::Acquire)
                || !cfg!(target_os = "macos")
                || method != "session/prompt"
                || id != 3
                || admitted.is_none()
                || !self.peer_pin.as_ref().is_some_and(|p| p.mac_workspace())
                || bytes.is_empty()
                || bytes.len() > 128 * 1024
                || bytes.iter().any(|byte| matches!(*byte, 0 | b'\r' | b'\n'))
            {
                return Err(OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.acpDocumentDenied",
                ));
            }
        }
        let (tx, rx) = oneshot::channel();
        {
            let mut st = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            if st
                .capabilities
                .as_ref()
                .is_some_and(|caps| caps.version == AcpProtocolVersion::V2)
            {
                let sid = st.session_id.clone();
                st.v2.begin(id, method, &params, sid.as_deref())?;
            }
            if method == "session/prompt" {
                if st.active_prompt.is_some() || self.stopped.load(Ordering::Acquire) {
                    return Err(OrchestrationError::new(
                        ErrorCode::Conflict,
                        false,
                        "orch.error.turnAlreadyActive",
                    ));
                }
                st.active_prompt = Some(id);
            }
            st.pending_rpc.insert(id, tx);
        }
        let payload = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}).to_string();
        if let Err(err) = self
            .write_admitted(method, payload, admitted, prelude)
            .await
        {
            self.shared
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .pending_rpc
                .remove(&id);
            return Err(err);
        }
        Ok((id, rx))
    }

    pub(super) async fn write_frame(
        &self,
        method: &str,
        payload: String,
    ) -> Result<(), OrchestrationError> {
        self.write_admitted(method, payload, None, None).await
    }

    pub(super) async fn write_admitted(
        &self,
        method: &str,
        payload: String,
        admitted: Option<Box<dyn FnOnce() -> bool + Send>>,
        prelude: Option<WorkspacePrelude>,
    ) -> Result<(), OrchestrationError> {
        #[cfg(not(target_os = "macos"))]
        debug_assert!(prelude.is_none());
        let (tx, rx) = oneshot::channel();
        crate::orchestration::launch_admission::enqueue(method, || {
            self.writer_tx
                .send(AcpWrite {
                    payload,
                    #[cfg(target_os = "macos")]
                    prelude,
                    admitted,
                    flushed: Some(tx),
                })
                .map_err(|_| {
                    OrchestrationError::new(
                        ErrorCode::RuntimeUnavailable,
                        false,
                        "orch.error.acpWriterClosed",
                    )
                })
        })?;
        if matches!(
            tokio::time::timeout(Duration::from_secs(5), rx).await,
            Ok(Ok(true))
        ) {
            Ok(())
        } else {
            Err(OrchestrationError::new(
                ErrorCode::EffectUnknown,
                false,
                "orch.error.acpWriterClosed",
            ))
        }
    }
}
