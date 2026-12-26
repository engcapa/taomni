//! Remove only terminal metadata, never offers, in-progress transfers, final
//! files, partials, or content. A cold identity needs no download worker.
use super::{
    DownloadManager,
    journal::{Journal, LoadOutcome},
};
use crate::browser::model::{BrowserError, DownloadDelta};
use crate::runtime::paths::ProfilePaths;
impl DownloadManager {
    pub(crate) fn clear_completed_range(&self, since: u64, until: u64) -> Result<(), BrowserError> {
        let mut s = self.inner.lock_state();
        let mut keep = Vec::new();
        let mut removed = Vec::new();
        for t in s.tasks.drain(..) {
            let r = &t.record;
            if matches!(
                r.state,
                crate::browser::model::DownloadState::Completed
                    | crate::browser::model::DownloadState::Cancelled
            ) && (since..=until).contains(&r.completed_at.unwrap_or(r.updated_at))
            {
                removed.push(t)
            } else {
                keep.push(t)
            }
        }
        s.tasks = keep;
        if removed.is_empty() {
            return Ok(());
        }
        if let Err(e) = self.inner.persist(&s) {
            s.tasks.extend(removed);
            return Err(e);
        }
        drop(s);
        for t in removed {
            self.inner.emit(
                DownloadDelta {
                    removed_task_id: Some(t.record.id),
                    ..Default::default()
                },
                Some(&t.owner_window),
            );
        }
        Ok(())
    }
    pub(crate) fn clear_cold_range(
        p: &ProfilePaths,
        since: u64,
        until: u64,
    ) -> Result<(), BrowserError> {
        let journal = Journal::new(p);
        let mut rows = match journal.load(p) {
            LoadOutcome::Missing => return Ok(()),
            LoadOutcome::Loaded(v) => v,
            LoadOutcome::Corrupt(e)
            | LoadOutcome::KeyUnavailable(e)
            | LoadOutcome::Unsupported(e) => return Err(e),
        };
        let n = rows.len();
        rows.retain(|r| {
            !matches!(
                r.state,
                crate::browser::model::DownloadState::Completed
                    | crate::browser::model::DownloadState::Cancelled
            ) || !(since..=until).contains(&r.completed_at.unwrap_or(r.updated_at))
        });
        if rows.len() != n {
            journal.save(p, &rows)?
        }
        Ok(())
    }
}
