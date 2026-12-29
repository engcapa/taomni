//! End one local process tree. Only the normal session-close path can
//! use its exit proof for dispatch settlement. Reconnection never does.
use super::*;

impl AcpActor {
    pub(super) async fn stop_transport(&self) -> ProcessExitProof {
        self.stopped.store(true, Ordering::Release);
        let _ = self.writer_tx.send(String::new().into());
        if let Some(h) = self.writer_task.lock().await.take() {
            let _ = tokio::time::timeout(Duration::from_millis(400), h).await;
        }
        let proof = self.child.lock().await.stop().await;
        if let Some(h) = self.reader_task.lock().await.take() {
            let _ = tokio::time::timeout(Duration::from_secs(1), h).await;
        }
        proof
    }
}
