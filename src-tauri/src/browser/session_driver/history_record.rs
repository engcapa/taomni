//! Commit-time history recording and one-time key availability notices.
use super::*;
impl BrowserService {
    pub(super) fn record_visit(
        &self,
        inner: &mut Inner,
        window: &str,
        url: &str,
        title: &str,
        received_at: u64,
    ) -> Option<String> {
        let history = inner.history.as_mut()?;
        let generation = history.history_generation().ok()?;
        let recorded = match history.add_visit(url, title, received_at, generation) {
            Ok(entry) => entry.map(|entry| entry.id),
            Err(error) => {
                let key_problem = matches!(
                    error.detail_id.as_deref(),
                    Some("key-unavailable") | Some("key-permissions")
                );
                if key_problem && !inner.key_notice_emitted {
                    inner.key_notice_emitted = true;
                    let detail = error
                        .detail_id
                        .clone()
                        .unwrap_or_else(|| "key-unavailable".into());
                    self.push_notice(
                        inner,
                        window,
                        None,
                        "STORAGE_FAILED",
                        Some(&detail),
                        Some("retry"),
                        None,
                    );
                }
                None
            }
        };
        recorded
    }
}
