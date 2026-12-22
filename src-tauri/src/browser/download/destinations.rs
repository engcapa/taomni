//! Profile-wide destination reservations. A background or parked identity may
//! own a target, but no foreign task ID, URL or destination is returned to UI.
use super::{
    journal::{Journal, LoadOutcome},
    publish::{DirIdentity, ResolvedTarget},
    state::{Inner, ManagerState},
};
use crate::browser::{
    identity,
    model::{BrowserError, DownloadState},
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
};

#[derive(Default)]
pub(crate) struct Directory {
    pub gate: Mutex<()>,
    sessions: Mutex<Vec<Weak<Inner>>>,
}
#[derive(Default)]
pub(crate) struct View {
    entries: Vec<(PathBuf, Option<DirIdentity>)>,
}
fn reserved(state: DownloadState, can_cleanup: bool, publish_pending: bool) -> bool {
    !matches!(state, DownloadState::Completed | DownloadState::Cancelled)
        || can_cleanup
        || publish_pending
}
fn name_eq(a: &Path, b: &Path) -> bool {
    let (Some(a), Some(b)) = (a.file_name(), b.file_name()) else {
        return false;
    };
    #[cfg(any(windows, target_os = "macos"))]
    {
        use unicode_normalization::UnicodeNormalization;
        a.to_string_lossy()
            .nfc()
            .flat_map(char::to_lowercase)
            .eq(b.to_string_lossy().nfc().flat_map(char::to_lowercase))
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        a == b
    }
}
pub(super) fn same_path(a: &Path, ad: Option<&DirIdentity>, b: &Path, bd: &DirIdentity) -> bool {
    if !name_eq(a, b) {
        return false;
    }
    a.parent() == b.parent()
        || ad.is_some_and(|ad| {
            ad.dev.is_some() && ad.ino.is_some() && ad.dev == bd.dev && ad.ino == bd.ino
        })
}
impl View {
    pub fn conflicts(&self, path: &Path, dir: &DirIdentity) -> bool {
        self.entries
            .iter()
            .any(|(p, id)| same_path(p, id.as_ref(), path, dir))
    }
    pub fn conflict(&self, t: &ResolvedTarget) -> bool {
        self.conflicts(&t.target, &t.dir_identity)
    }
    fn collect(&mut self, s: &ManagerState) {
        for t in &s.tasks {
            if reserved(
                t.record.state,
                t.record.can_cleanup,
                t.record.publish_pending,
            ) {
                self.entries
                    .push((t.record.target_path.clone(), t.record.dir_identity.clone()));
            }
        }
        for d in &s.decisions {
            self.entries
                .push((d.target_path.clone(), Some(d.dir_identity.clone())));
        }
    }
}
impl Directory {
    pub fn register(&self, inner: &Arc<Inner>) {
        let mut i = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        i.retain(|v| v.strong_count() > 0);
        i.push(Arc::downgrade(inner));
    }
    /// Caller holds the shared choice gate *before* taking its own manager
    /// lock. Never hold the registry lock while reading another manager.
    pub fn snapshot(&self, current: &Arc<Inner>) -> Result<View, BrowserError> {
        let all = self
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter_map(Weak::upgrade)
            .collect::<Vec<_>>();
        let mut v = View::default();
        let mut loaded = HashSet::new();
        for s in all {
            if s.reservations_loaded
                .load(std::sync::atomic::Ordering::Acquire)
                && let Some(root) = &s.paths.browser_partition
            {
                loaded.insert(root.clone());
            }
            if !Arc::ptr_eq(&s, current)
                && s.paths.browser_partition != current.paths.browser_partition
            {
                v.collect(&s.lock_state());
            }
        }
        let paths = &current.paths;
        let Some(catalog) =
            identity::storage::read_directory_file::<identity::directory::StoredDirectory>(paths)?
        else {
            return Ok(v);
        };
        identity::directory::validate_directory(&catalog)?;
        for id in catalog
            .identities
            .iter()
            .map(|x| &x.id)
            .chain(catalog.cleanup_pending.iter())
        {
            let root = identity::storage::identities_root(paths)
                .join(identity::storage::safe_identity_id(id)?);
            if loaded.contains(&root) {
                continue;
            }
            let mut scoped = paths.clone();
            scoped.browser_partition = Some(root);
            if v.entries.len() > 50_000 {
                return Err(BrowserError::storage("target-reservations-limit"));
            }
            match Journal::new(&scoped).load(&scoped) {
                LoadOutcome::Missing => {}
                LoadOutcome::Loaded(tasks) => {
                    for t in tasks {
                        if reserved(t.state, t.can_cleanup, t.publish_pending) {
                            v.entries.push((t.target_path.into(), t.dir_identity));
                        }
                    }
                }
                _ => return Err(BrowserError::storage("target-reservations-unavailable")),
            }
        }
        Ok(v)
    }
}
