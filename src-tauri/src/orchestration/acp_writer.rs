//! A single transport writer. Per-entity controls recheck the live actor
//! after any earlier writes have drained.
use super::*;

pub(super) struct AcpWrite {
    pub payload: String,
    pub admitted: Option<Box<dyn FnOnce() -> bool + Send>>,
    pub flushed: Option<oneshot::Sender<bool>>,
}
impl From<String> for AcpWrite {
    fn from(payload: String) -> Self {
        Self {
            payload,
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
            let ok = stdin.write_all(payload.as_bytes()).await.is_ok()
                && stdin.write_all(b"\n").await.is_ok()
                && stdin.flush().await.is_ok();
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

impl AcpActor {
    pub(super) async fn write_frame(
        &self,
        method: &str,
        payload: String,
    ) -> Result<(), OrchestrationError> {
        self.write_admitted(method, payload, None).await
    }

    pub(super) async fn write_admitted(
        &self,
        method: &str,
        payload: String,
        admitted: Option<Box<dyn FnOnce() -> bool + Send>>,
    ) -> Result<(), OrchestrationError> {
        let (tx, rx) = oneshot::channel();
        crate::orchestration::launch_admission::enqueue(method, || {
            self.writer_tx
                .send(AcpWrite {
                    payload,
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
