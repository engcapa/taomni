//! Profile-owned transport for the calculator's fixed ECB endpoint.

use std::{io::Read, path::PathBuf, sync::Arc};
use tokio::sync::{Mutex, MutexGuard};

use super::{
    LifecycleState, PluginRegistry,
    data_contract::{open_regular, require_directory},
    download::{
        DownloadError, DownloadManager, DownloadPhase, DownloadProgress, DownloadRequest,
        HttpDownloadService, ProxyRoute, validate_download_paths_within_root,
    },
};

pub(crate) const CALCULATOR: &str = "calculator";
pub(crate) const ACCEPT: &str = "calculator/rates/accept";
pub(crate) const MAX_BYTES: u64 = 16 * 1024;
const SOURCE_URL: &str = "https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml";
const TASK: &str = "calculator-ecb-rates";

type Review = Option<Result<(), String>>;

pub(crate) struct RateUpdates {
    registry: Arc<PluginRegistry>,
    root: PathBuf,
    downloads: DownloadManager,
    review: Mutex<Review>,
}

impl RateUpdates {
    pub(crate) fn new(service: HttpDownloadService, registry: Arc<PluginRegistry>) -> Arc<Self> {
        let root = registry.root().join("calculator/runtime/rates");
        let downloads = DownloadManager::persistent(service, root.clone());
        Arc::new(Self {
            registry,
            root,
            downloads,
            review: Mutex::new(None),
        })
    }

    pub(crate) async fn start(
        self: &Arc<Self>,
        service: impl FnOnce() -> Result<HttpDownloadService, String>,
    ) -> Result<DownloadProgress, String> {
        let mut review = self.review.lock().await;
        self.ensure_enabled()?;
        self.prepare_staging()?;
        if let Some(progress) = self.downloads.snapshot(TASK).await {
            if matches!(
                progress.phase,
                DownloadPhase::Connecting | DownloadPhase::Downloading | DownloadPhase::Verifying
            ) {
                return Ok(progress);
            }
            self.downloads.wait_idle(TASK).await;
            self.review_progress(progress, &mut review).await;
        }
        let service = service()?;
        let request = DownloadRequest {
            id: TASK.into(),
            url: SOURCE_URL.into(),
            partial_path: self.root.join("ecb.part"),
            completed_path: self.completed(),
            expected_total: None,
            expected_sha256: None,
            proxy: ProxyRoute::NoProxy,
        };
        validate_download_paths_within_root(
            &request.partial_path,
            &request.completed_path,
            &self.root,
        )
        .map_err(|error| error.to_string())?;
        match tokio::fs::remove_file(&request.completed_path).await {
            Ok(()) => (),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(_) => return Err("Previous reference-rate staging could not be removed".into()),
        }
        match self.downloads.start_with_service(request, service).await {
            Ok(worker) => {
                *review = None;
                let updates = self.clone();
                tauri::async_runtime::spawn(async move {
                    if worker.wait().await.is_ok() {
                        let _ = updates.status().await;
                    }
                });
            }
            Err(DownloadError::AlreadyActive(_)) => (),
            Err(error) => return Err(error.to_string()),
        }
        self.downloads
            .snapshot(TASK)
            .await
            .ok_or("Reference-rate update is unavailable".into())
    }

    pub(crate) async fn status(&self) -> Result<Option<DownloadProgress>, String> {
        let mut review = self.review.lock().await;
        self.ensure_enabled()?;
        self.prepare_staging()?;
        let Some(progress) = self.downloads.snapshot(TASK).await else {
            return Ok(None);
        };
        Ok(Some(self.review_progress(progress, &mut review).await))
    }

    pub(crate) async fn cancel(&self) -> Result<DownloadProgress, String> {
        let mut review = self.review.lock().await;
        self.ensure_enabled()?;
        let progress = self
            .downloads
            .cancel(TASK)
            .await
            .map_err(|error| error.to_string())?;
        Ok(self.review_progress(progress, &mut review).await)
    }

    /// Hold admission closed until the registry changes lifecycle state.
    pub(crate) async fn quiesce(&self, uninstall: bool) -> Result<MutexGuard<'_, Review>, String> {
        let mut review = self.review.lock().await;
        if !self.root.exists() {
            return Ok(review);
        }
        self.prepare_staging()?;
        if let Some(progress) = self.downloads.snapshot(TASK).await {
            if matches!(
                progress.phase,
                DownloadPhase::Connecting | DownloadPhase::Downloading | DownloadPhase::Verifying
            ) {
                self.downloads
                    .cancel(TASK)
                    .await
                    .map_err(|error| error.to_string())?;
            }
            self.downloads.wait_idle(TASK).await;
            if uninstall {
                self.downloads
                    .forget(TASK)
                    .await
                    .map_err(|error| error.to_string())?;
                *review = None;
            }
        }
        Ok(review)
    }

    pub(crate) async fn shutdown(&self) {
        self.downloads.shutdown_and_wait().await;
        let _review = self.review.lock().await;
    }

    fn completed(&self) -> PathBuf {
        self.root.join("ecb.xml")
    }

    fn prepare_staging(&self) -> Result<(), String> {
        let parent = self.root.parent().expect("a download staging directory");
        let owner = parent.parent().expect("a module directory");
        require_directory(owner).map_err(|error| error.to_string())?;
        for path in [parent, &self.root] {
            match std::fs::create_dir(path) {
                Ok(()) => (),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(_) => {
                    return Err("Reference-rate staging directory could not be created".into());
                }
            }
            require_directory(path).map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    fn ensure_enabled(&self) -> Result<(), String> {
        if self
            .registry
            .get(CALCULATOR)
            .is_some_and(|record| record.state == LifecycleState::Enabled)
        {
            Ok(())
        } else {
            Err("Calculator is no longer enabled".into())
        }
    }

    async fn review_progress(
        &self,
        mut progress: DownloadProgress,
        review: &mut Review,
    ) -> DownloadProgress {
        if progress.phase != DownloadPhase::Completed {
            return progress;
        }
        if review.is_none() {
            *review = Some(self.accept().await);
        }
        if let Some(Err(error)) = review {
            progress.phase = DownloadPhase::Failed;
            progress.error = Some(error.clone());
        }
        progress
    }

    async fn accept(&self) -> Result<(), String> {
        let path = self.completed();
        let registry = self.registry.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let mut xml = String::new();
            open_regular(&path)
                .map_err(|_| "Downloaded ECB feed is unavailable")?
                .take(MAX_BYTES + 1)
                .read_to_string(&mut xml)
                .map_err(|_| "Downloaded ECB feed is not UTF-8")?;
            if xml.len() as u64 > MAX_BYTES {
                return Err("Downloaded ECB feed exceeds the size limit".into());
            }
            registry
                .invoke(CALCULATOR, ACCEPT, serde_json::Value::String(xml))
                .map_err(|error| error.to_string())?;
            Ok(())
        })
        .await
        .map_err(|_| "Reference-rate verification could not finish")?
    }
}
