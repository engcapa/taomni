//! Physical lifetime of one private environment. The Core-chosen ID is not
//! an identity catalog entry and must never become a normal routing target.
use super::*;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
fn invalid() -> BrowserError {
    BrowserError::storage("private-session-storage")
}
const MARKER: &str = ".session-owner-v1";
fn owned_id(s: &str) -> bool {
    s.strip_prefix("priv-").is_some_and(|x| {
        x.len() == 32
            && x.bytes()
                .all(|v| v.is_ascii_hexdigit() && !v.is_ascii_uppercase())
    })
}
fn root(paths: &ProfilePaths) -> PathBuf {
    paths.data.join("browser").join("private-sessions")
}
fn stamp(path: &Path, id: &str) -> Result<fs::File, BrowserError> {
    let mut options = fs::OpenOptions::new();
    options.create_new(true).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut f = options.open(path.join(MARKER)).map_err(|_| invalid())?;
    f.try_lock().map_err(|_| invalid())?;
    f.write_all(id.as_bytes())
        .and_then(|_| f.sync_all())
        .map_err(|_| invalid())?;
    Ok(f)
}
fn new_partition(paths: &ProfilePaths, id: &str) -> Result<(ProfilePaths, fs::File), BrowserError> {
    if !owned_id(id) {
        return Err(invalid());
    }
    let parent = root(paths);
    crate::browser::paths::ensure_beneath(&paths.data, &parent, true)?;
    let dir = parent.join(id);
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&dir).map_err(|_| invalid())?;
    let owner = stamp(&dir, id)?;
    let mut scoped = paths.clone();
    scoped.browser_partition = Some(dir);
    Ok((scoped, owner))
}
impl BrowserRuntime {
    /// Only an already-authenticated local browser shell calls this function.
    /// Multiple private windows share this one service; ordinary and remote
    /// contexts never receive a reference to its databases or native engine.
    pub(crate) fn reserve_private(
        &self,
        caller: &str,
    ) -> Result<(String, Arc<BrowserService>), BrowserError> {
        let _switch = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        if caller != MAIN_WINDOW && !is_detached_label(caller) {
            return Err(BrowserError::policy_denied("private-shell"));
        }
        let source = self.service_for(caller)?;
        let active = source
            .lock()
            .session
            .leases
            .iter()
            .any(|l| l.window_label == caller);
        if !active {
            return Err(BrowserError::stale_owner("private-shell"));
        }
        let mut reg = self.registry.lock().unwrap_or_else(|e| e.into_inner());
        if reg.shutting_down {
            return Err(BrowserError::unavailable("shutting-down"));
        }
        let service = if let Some(id) = &reg.private_id {
            reg.services.get(id).cloned().ok_or_else(invalid)?
        } else {
            let id = identity::new_id("priv");
            let (paths, owner_guard) = new_partition(&self.paths, &id)?;
            reg.private_owner_guard = Some(owner_guard);
            let mut s = BrowserService::new(paths, reg.generation.clone());
            s.scope = Some(Scope {
                id: id.clone(),
                owners: self.owners.clone(),
            });
            s.directory_gate = self.directory_gate.clone();
            s.inner
                .get_mut()
                .unwrap_or_else(|e| e.into_inner())
                .vault_locked = reg.vault_locked;
            let s = Arc::new(s);
            reg.private_id = Some(id.clone());
            reg.services.insert(id, s.clone());
            s
        };
        let uuid = uuid::Uuid::new_v4().to_string();
        let label = format!("browser-{uuid}");
        self.owners
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(label, service.scoped_id().ok_or_else(invalid)?.into());
        Ok((uuid, service))
    }
}

/// No archive or renderer supplies a directory name. Never traverse links.
/// Reports unknown top-level files rather than deleting possible user output.
pub(super) fn sweep_abandoned(paths: &ProfilePaths) -> Result<usize, BrowserError> {
    use std::io::Read;
    let base = root(paths);
    if !crate::browser::paths::ensure_beneath(&paths.data, &base, false)? {
        return Ok(0);
    }
    let mut count = 0usize;
    for entry in fs::read_dir(&base).map_err(|_| invalid())? {
        let entry = entry.map_err(|_| invalid())?;
        let id = entry.file_name();
        let Some(id) = id.to_str().filter(|id| owned_id(id)) else {
            continue;
        };
        let dir = entry.path();
        if !crate::browser::paths::ensure_beneath(&paths.data, &dir, false)? {
            continue;
        }
        let path = dir.join(MARKER);
        let mut opts = fs::OpenOptions::new();
        opts.read(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            opts.custom_flags(0x00200000);
        }
        let mut guard = opts.open(&path).map_err(|_| invalid())?;
        let m = guard.metadata().map_err(|_| invalid())?;
        if crate::plugin::data_contract::is_link(&m) || !m.is_file() || m.len() > 80 {
            return Err(invalid());
        }
        match guard.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => continue,
            Err(_) => return Err(invalid()),
        }
        let mut owner = String::new();
        guard.read_to_string(&mut owner).map_err(|_| invalid())?;
        if owner != id {
            return Err(invalid());
        }
        let mut entries = Vec::new();
        collect_owned(&dir, 0, &mut entries)?;
        let mut scoped = paths.clone();
        scoped.browser_partition = Some(dir.clone());
        crate::browser::download::private_parts::sweep(&scoped)?;
        // Only delete after the external witnessed partials are reconciled.
        // The sweep may itself have removed receipt files.
        entries.clear();
        collect_owned(&dir, 0, &mut entries)?;
        for (p, is_dir) in entries {
            if is_dir {
                fs::remove_dir(p)
            } else {
                fs::remove_file(p)
            }
            .map_err(|_| invalid())?;
        }
        // Windows cannot remove a held file until its handle closes. This
        // retired ID will never be reopened by an active session.
        drop(guard);
        fs::remove_file(path).map_err(|_| invalid())?;
        fs::remove_dir(dir).map_err(|_| invalid())?;
        count += 1;
    }
    Ok(count)
}
fn collect_owned(
    dir: &Path,
    depth: u8,
    result: &mut Vec<(PathBuf, bool)>,
) -> Result<(), BrowserError> {
    if depth > 64 {
        return Err(invalid());
    }
    for entry in fs::read_dir(dir).map_err(|_| invalid())? {
        if result.len() > 100_000 {
            return Err(invalid());
        }
        let e = entry.map_err(|_| invalid())?;
        let p = e.path();
        let m = fs::symlink_metadata(&p).map_err(|_| invalid())?;
        if crate::plugin::data_contract::is_link(&m) {
            return Err(invalid());
        }
        if depth == 0 {
            let n = e.file_name();
            let n = n.to_str().ok_or_else(invalid)?;
            if n == MARKER && m.is_file() {
                continue;
            }
            if !m.is_dir() || !matches!(n, "private" | "sites") {
                return Err(invalid());
            }
        }
        if m.is_dir() {
            collect_owned(&p, depth + 1, result)?;
        } else if !m.is_file() {
            return Err(invalid());
        }
        result.push((p, m.is_dir()));
    }
    Ok(())
}

#[derive(Clone)]
pub(crate) struct PrivateEnd {
    token: String,
    signature: Vec<String>,
    expires: u64,
    approved: bool,
}
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PrivateReview {
    pub pending: usize,
    pub token: Option<String>,
    pub approved: bool,
}
impl BrowserService {
    fn private_signature(
        &self,
        i: &Inner,
        caller: &str,
    ) -> Result<(Vec<String>, usize), BrowserError> {
        let scope = self.scope.as_ref().ok_or_else(invalid)?;
        let windows = scope.owners.read().unwrap_or_else(|e| e.into_inner());
        if windows.get(caller) != Some(&scope.id) {
            return Err(BrowserError::stale_owner("private-window"));
        }
        let mut w: Vec<_> = windows
            .iter()
            .filter(|(_, id)| *id == &scope.id)
            .map(|(w, _)| w.clone())
            .collect();
        if w.len() != 1 || w[0] != caller {
            return Ok((Vec::new(), 0));
        }
        let l = i
            .session
            .leases
            .iter()
            .find(|l| l.window_label == caller)
            .ok_or_else(|| BrowserError::stale_owner("private-lease"))?;
        w.push(i.generation.clone());
        w.push(l.lease_id.clone());
        w.push(l.epoch.to_string());
        let ids = Self::private_exit_keys(i);
        let count = ids.len();
        w.extend(ids);
        Ok((w, count))
    }
    pub(super) fn private_exit_keys(i: &Inner) -> Vec<String> {
        let (tasks, offers, decisions) = i
            .download
            .as_ref()
            .map(|d| d.snapshot())
            .unwrap_or_default();
        let mut ids: Vec<_> = tasks
            .into_iter()
            .filter(|t| {
                !matches!(t.state, DownloadState::Completed | DownloadState::Cancelled)
                    || t.can_cleanup
            })
            .map(|t| format!("task:{}", t.id))
            .chain(offers.into_iter().map(|o| format!("offer:{}", o.offer_id)))
            .chain(
                decisions
                    .into_iter()
                    .map(|d| format!("choice:{}", d.decision_id)),
            )
            .collect();
        ids.sort();
        ids
    }
    pub(crate) fn private_review(
        &self,
        caller: &str,
        token: Option<&str>,
    ) -> Result<PrivateReview, BrowserError> {
        if !self.paths.private_browser() {
            return Err(BrowserError::policy_denied("private-only"));
        }
        let mut inner = self.lock();
        let (signature, pending) = self.private_signature(&inner, caller)?;
        if pending == 0 {
            inner.private_end = None;
            return Ok(PrivateReview {
                pending,
                token: None,
                approved: true,
            });
        }
        let now = crate::browser::store::now_ms();
        if let Some(token) = token {
            let Some(t) = inner
                .private_end
                .as_mut()
                .filter(|t| t.token == token && t.expires > now && t.signature == signature)
            else {
                return Err(BrowserError::stale_owner("private-close-changed"));
            };
            t.approved = true;
            return Ok(PrivateReview {
                pending,
                token: None,
                approved: true,
            });
        }
        let token = identity::new_id("end");
        inner.private_end = Some(PrivateEnd {
            token: token.clone(),
            signature,
            expires: now.saturating_add(60_000),
            approved: false,
        });
        Ok(PrivateReview {
            pending,
            token: Some(token),
            approved: false,
        })
    }
    pub(crate) fn private_unmounted_empty(&self, i: &Inner, label: &str) -> bool {
        if !self.paths.private_browser()
            || i.session.active_lease_for(label).is_some()
            || i.session
                .group_for_window(label)
                .is_some_and(|g| !g.tabs.is_empty())
            || i.session
                .transfers
                .iter()
                .any(|t| t.target_window == label || t.source_window == label)
        {
            return false;
        }
        i.download.as_ref().is_none_or(|d| {
            let (t, o, c) = d.snapshot();
            o.is_empty()
                && c.is_empty()
                && !t.iter().any(|v| {
                    !matches!(v.state, DownloadState::Completed | DownloadState::Cancelled)
                        || v.can_cleanup
                })
        })
    }
    pub(crate) fn commit_private_close(
        &self,
        i: &mut Inner,
        caller: &str,
    ) -> Result<(), BrowserError> {
        let (signature, pending) = self.private_signature(i, caller)?;
        if pending > 0
            && !i.private_end.as_ref().is_some_and(|t| {
                t.approved
                    && t.expires > crate::browser::store::now_ms()
                    && t.signature == signature
            })
        {
            return Err(BrowserError::policy_denied("private-close-confirm"));
        }
        i.private_end = None;
        i.closing_windows.insert(caller.into());
        i.outbox.push(EmitJob::CloseWindow {
            window: caller.into(),
        });
        Ok(())
    }
}
impl BrowserRuntime {
    /// Never reveal a session ID, directory, task, site, or number of files
    /// to the ordinary shell. Live sessions are skipped by their kernel lock.
    pub(crate) fn private_cleanup(&self, retry: bool) -> bool {
        if retry {
            let _guard = self.transition.lock().unwrap_or_else(|e| e.into_inner());
            let pending = sweep_abandoned(&self.paths).is_err();
            self.registry
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .private_cleanup_pending = pending;
        }
        self.registry
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .private_cleanup_pending
    }
    /// After whole-app consent, retire the temporary actor through exactly the
    /// same witnessed cleanup path as a normal last-window close.
    pub(super) fn finalize_private_windows(&self) {
        let id = self
            .registry
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .private_id
            .clone();
        let Some(id) = id else {
            return;
        };
        let labels = self
            .owners
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .filter(|(_, v)| **v == id)
            .map(|(k, _)| k.clone())
            .collect::<Vec<_>>();
        for label in labels {
            self.release_private_window(&label);
        }
    }
    pub(crate) fn release_private_window(&self, label: &str) -> bool {
        let _transition = self.transition.lock().unwrap_or_else(|e| e.into_inner());
        let mut reg = self.registry.lock().unwrap_or_else(|e| e.into_inner());
        let Some(private_id) = reg.private_id.clone() else {
            return false;
        };
        let next = {
            let mut owners = self.owners.write().unwrap_or_else(|e| e.into_inner());
            if owners.get(label) != Some(&private_id) {
                return false;
            }
            owners.remove(label);
            owners
                .iter()
                .find(|(_, id)| *id == &private_id)
                .map(|(w, _)| w.clone())
        };
        if let Some(next) = next {
            if let Some(s) = reg.services.get(&private_id)
                && let Some(d) = s.lock().download.as_ref()
            {
                d.transfer_owner(label, &next);
            }
            return true;
        }
        let service = reg.services.remove(&private_id);
        reg.private_id = None;
        let owner = reg.private_owner_guard.take();
        drop(reg);
        drop(_transition);
        if let Some(s) = service {
            let d = s.lock().download.clone();
            if let Some(d) = d {
                if let Err(e) = d.prepare_exit() {
                    tracing::warn!(detail=?e.code,"Private transfer teardown pending");
                }
                for t in d.snapshot().0 {
                    if !matches!(t.state, DownloadState::Completed | DownloadState::Cancelled) {
                        let _ = d.cancel(&t.id);
                    }
                    if d.snapshot().0.iter().any(|x| x.id == t.id && x.can_cleanup) {
                        let _ = d.cleanup(&t.id);
                    }
                }
            }
            if let Some(app) = s.app_handle() {
                s.shutdown(&app);
            }
        }
        drop(owner);
        if self.private_cleanup(true) {
            tracing::warn!(
                detail = "private-cleanup-pending",
                "Private browser cleanup awaits retry"
            );
        }
        true
    }
}
