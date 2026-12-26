use crate::filebrowser::transfer;
use crate::filebrowser::transfer::ProgressPayload;
use crate::filebrowser::transfer::TransferHandle;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;
use tauri::AppHandle;
use tauri::Emitter;

pub(super) const CHUNK_SIZE: usize = 64 * 1024;

pub(super) fn emit_progress(
    app: &AppHandle,
    transfer_id: &str,
    bytes: u64,
    total: u64,
    started: Instant,
) {
    let elapsed = started.elapsed().as_secs_f64().max(1e-3);
    let rate = (bytes as f64) / elapsed;
    let remaining = total.saturating_sub(bytes) as f64;
    let eta = if rate > 0.0 { remaining / rate } else { 0.0 };
    let _ = app.emit(
        &format!("sftp-progress-{}", transfer_id),
        ProgressPayload {
            bytes,
            total,
            rate,
            eta,
        },
    );
    transfer::touch();
}

pub(super) fn emit_paused(app: &AppHandle, transfer_id: &str, bytes: u64, total: u64) {
    // Send a zero-rate frame so the UI flips into the "paused" badge.
    let _ = app.emit(
        &format!("sftp-paused-{}", transfer_id),
        ProgressPayload {
            bytes,
            total,
            rate: 0.0,
            eta: 0.0,
        },
    );
}

pub(super) struct Progress<'a> {
    pub app: &'a AppHandle,
    pub id: &'a str,
    pub handle: &'a TransferHandle,
    pub total: u64,
    pub completed: &'a AtomicU64,
    pub started: Instant,
}
impl Progress<'_> {
    pub(super) fn phase(&self, phase: &str, resume_bytes: u64, restarted: bool) {
        use tauri::Emitter;
        let _ = self.app.emit(
            &format!("sftp-progress-{}", self.id),
            serde_json::json!({
                "bytes": self.completed.load(Ordering::SeqCst), "total": self.total,
                "rate": 0, "eta": 0, "phase": phase,
                "resumeBytes": resume_bytes, "restarted": restarted,
            }),
        );
    }
    pub(super) async fn ready(&self) -> Result<(), String> {
        if self.handle.is_cancelled() {
            return Err("transfer cancelled".into());
        }
        if self.handle.is_paused() {
            emit_paused(
                self.app,
                self.id,
                self.completed.load(Ordering::SeqCst),
                self.total,
            );
            self.handle.wait_while_paused().await;
        }
        if self.handle.is_cancelled() {
            return Err("transfer cancelled".into());
        }
        Ok(())
    }
    pub(super) fn advance(&self, bytes: usize) {
        let count = self.completed.fetch_add(bytes as u64, Ordering::SeqCst) + bytes as u64;
        emit_progress(self.app, self.id, count, self.total, self.started);
    }
}
