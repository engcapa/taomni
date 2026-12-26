//! Application-profile admission: bounded live network transfers and pending
//! offers. Native responses are held with zero app-owned body bytes until
//! admission (stricter than the 256 MiB pre-consent ceiling).
use crate::browser::model::{BrowserError, ErrorCode};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, Weak},
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

const ACTIVE: usize = 5;
const SITE: usize = 3;
const PENDING: usize = 10;
const LOW_SPACE: u64 = 1024 * 1024 * 1024;
pub(crate) struct Budget {
    pub destinations: super::destinations::Directory,
    all: Arc<Semaphore>,
    pending: Arc<Semaphore>,
    sites: Mutex<HashMap<String, Weak<Semaphore>>>,
}
impl Budget {
    fn new() -> Self {
        Self {
            all: Arc::new(Semaphore::new(ACTIVE)),
            destinations: Default::default(),
            pending: Arc::new(Semaphore::new(PENDING)),
            sites: Mutex::new(HashMap::new()),
        }
    }
    pub(crate) fn for_profile(root: &Path) -> Arc<Self> {
        static PROFILES: OnceLock<Mutex<HashMap<PathBuf, Weak<Budget>>>> = OnceLock::new();
        let mut profiles = PROFILES
            .get_or_init(Default::default)
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        profiles.retain(|_, v| v.strong_count() > 0);
        let key = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_owned());
        if let Some(b) = profiles.get(&key).and_then(Weak::upgrade) {
            return b;
        }
        let b = Arc::new(Self::new());
        profiles.insert(key, Arc::downgrade(&b));
        b
    }
    pub(crate) fn offer_slot(&self) -> Result<OwnedSemaphorePermit, BrowserError> {
        self.pending.clone().try_acquire_owned().map_err(|_| {
            BrowserError::new(ErrorCode::PolicyDenied, true).detail("download-pending-limit")
        })
    }
    pub(crate) async fn admit(&self, site: &str) -> (OwnedSemaphorePermit, OwnedSemaphorePermit) {
        let per_site = {
            let mut sites = self.sites.lock().unwrap_or_else(|e| e.into_inner());
            sites.retain(|_, s| s.strong_count() > 0);
            let key = site.trim_end_matches('.').to_ascii_lowercase();
            match sites.get(&key).and_then(Weak::upgrade) {
                Some(s) => s,
                None => {
                    let s = Arc::new(Semaphore::new(SITE));
                    sites.insert(key, Arc::downgrade(&s));
                    s
                }
            }
        };
        let site = per_site
            .acquire_owned()
            .await
            .expect("budget semaphores are never closed");
        let all = self
            .all
            .clone()
            .acquire_owned()
            .await
            .expect("budget semaphores are never closed");
        (site, all)
    }
}
pub(super) fn warning(risk: Option<&'static str>, low: bool) -> Option<&'static str> {
    match (risk, low) {
        (Some(_), true) => Some("download-risk-low-space"),
        (None, true) => Some("download-low-space"),
        (r, false) => r,
    }
}
pub(super) fn low_space(target: &Path, profile: &Path) -> bool {
    [target, profile]
        .into_iter()
        .filter_map(|p| p.ancestors().find(|p| p.is_dir()))
        .filter_map(available)
        .any(|n| n < LOW_SPACE)
}
fn available(path: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        use std::{ffi::CString, os::unix::ffi::OsStrExt};
        let p = CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut out = std::mem::MaybeUninit::<libc::statvfs>::uninit();
        // SAFETY: valid path and output storage.
        if unsafe { libc::statvfs(p.as_ptr(), out.as_mut_ptr()) } != 0 {
            return None;
        }
        let out = unsafe { out.assume_init() };
        Some((out.f_bavail as u64).saturating_mul(out.f_frsize as u64))
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use winapi::um::fileapi::GetDiskFreeSpaceExW;
        let p: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut out = std::mem::MaybeUninit::uninit();
        if unsafe {
            GetDiskFreeSpaceExW(
                p.as_ptr(),
                out.as_mut_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        } == 0
        {
            return None;
        }
        let bytes = unsafe { out.assume_init() };
        Some(unsafe { *bytes.QuadPart() })
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn slots_are_shared_bounded_and_released_across_owners() {
        use std::time::Duration;
        let root = tempfile::tempdir().unwrap();
        let budget = Budget::for_profile(root.path());
        assert!(Arc::ptr_eq(&budget, &Budget::for_profile(root.path())));
        let mut pending: Vec<_> = (0..10).map(|_| budget.offer_slot().unwrap()).collect();
        assert_eq!(
            budget.offer_slot().unwrap_err().detail_id.as_deref(),
            Some("download-pending-limit")
        );
        pending.pop();
        assert!(budget.offer_slot().is_ok());
        let a: Vec<_> = futures::future::join_all((0..3).map(|_| budget.admit("site.test"))).await;
        assert!(
            tokio::time::timeout(Duration::from_millis(4), budget.admit("SITE.test."))
                .await
                .is_err()
        );
        let b = budget.admit("other").await;
        let c = budget.admit("third").await;
        assert!(
            tokio::time::timeout(Duration::from_millis(4), budget.admit("fourth"))
                .await
                .is_err()
        );
        drop(b);
        let _d = budget.admit("fourth").await;
        drop((a, c));
        assert!(warning(Some("download-active-content"), true) == Some("download-risk-low-space"));
        assert_eq!(warning(None, true), Some("download-low-space"));
        assert_eq!(warning(None, false), None);
    }
}
