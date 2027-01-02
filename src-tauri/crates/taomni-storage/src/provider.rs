use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub type Result<T> = std::result::Result<T, Error>;

/// Stable errors, safe to cross an IPC boundary. Never return a URL, path,
/// response body, cloud token or provider-specific request error to a renderer.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("CANCELLED")]
    Cancelled,
    #[error("TIMEOUT")]
    Timeout,
    #[error("INVALID_INPUT")]
    Invalid,
    #[error("UNSUPPORTED")]
    Unsupported,
    #[error("PERMISSION")]
    Permission,
    #[error("VAULT_LOCKED")]
    VaultLocked,
    #[error("HISTORY_MISSING")]
    HistoryMissing,
    #[error("FORKED")]
    Forked,
    #[error("ACCESS_REVOKED")]
    Revoked,
    #[error("AUTH_REQUIRED")]
    Authorization,
    #[error("RATE_LIMITED")]
    RateLimited,
    #[error("QUOTA")]
    Quota,
    #[error("NETWORK")]
    Network,
    #[error("RESULT_UNKNOWN")]
    Unknown,
    #[error("LOCAL_IO")]
    Local,
    #[error("NOT_FOUND")]
    Missing,
    #[error("INTEGRITY")]
    Integrity,
    #[error("AMBIGUOUS")]
    Ambiguous,
    #[error("UNSUPPORTED_VERSION")]
    Format,
    #[error("STALE_BASE")]
    Stale,
    #[error("MULTIPLE_HEADS")]
    Conflict,
    #[error("NAME_CONFLICT")]
    NameConflict,
    #[error("INCOMPLETE_HISTORY")]
    Incomplete,
    #[error("LIMIT_EXCEEDED")]
    Limit,
    #[error("OFFLINE_UNAVAILABLE")]
    NotCached,
    #[error("DEPENDENT_DRAFT")]
    Dependent,
    #[error("LINK_DIVERGED")]
    Diverged,
    #[error("LINK_MISSING")]
    LinkMissing,
}

impl From<std::io::Error> for Error {
    fn from(_: std::io::Error) -> Self {
        Self::Local
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub conditional_create: bool,
    pub atomic_update: bool,
    pub resumable_upload: bool,
    pub resumable_download: bool,
    pub native_read: bool,
    pub native_list: bool,
    pub native_write: bool,
    pub native_restore: bool,
    pub guaranteed_retention: bool,
    pub recoverable_receipts: bool,
}

impl Capabilities {
    pub fn native_history(self) -> bool {
        self.native_write
            && self.native_read
            && self.guaranteed_retention
            && self.recoverable_receipts
    }
}

/// Physical object atomicity never implies a conditional logical commit.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum WriteGuard {
    #[default]
    PreserveBranches,
    RequireAtomic,
}

/// Explicit business milestones. Even an unchanged catalog probe downloads
/// metadata, so byte counters alone cannot identify a user-visible transfer.
#[derive(Clone, Copy, Debug)]
pub enum Activity {
    Sync,
    Transfer,
    Observed,
    Committed,
    Request {
        retry: bool,
        header_wait: std::time::Duration,
    },
    Throttled(std::time::Duration),
}

type Progress = dyn Fn(&'static str, u64, Option<u64>) + Send + Sync;

#[derive(Clone)]
pub struct Context {
    pub cancel: CancellationToken,
    progress: Arc<Progress>,
    activity: Option<Arc<dyn Fn(Activity) + Send + Sync>>,
    deadline: Option<tokio::time::Instant>,
    pub(crate) retry_wait_limit: std::time::Duration,
    pub guard: WriteGuard,
}

impl Default for Context {
    fn default() -> Self {
        Self::new(CancellationToken::new(), |_, _, _| {})
    }
}

impl Context {
    pub fn new(
        cancel: CancellationToken,
        report: impl Fn(&'static str, u64, Option<u64>) + Send + Sync + 'static,
    ) -> Self {
        Self {
            cancel,
            progress: Arc::new(report),
            activity: None,
            deadline: None,
            retry_wait_limit: std::time::Duration::from_secs(120),
            guard: WriteGuard::default(),
        }
    }

    pub fn with_activity(mut self, observe: impl Fn(Activity) + Send + Sync + 'static) -> Self {
        self.activity = Some(Arc::new(observe));
        self
    }

    pub fn activity(&self, event: Activity) {
        if let Some(observer) = &self.activity {
            observer(event);
        }
    }

    /// A serial background worker can release its lease rather than sleep
    /// through a provider delay. Interactive callers retain cancellable retries.
    pub fn with_retry_wait_limit(mut self, limit: std::time::Duration) -> Self {
        self.retry_wait_limit = limit;
        self
    }

    pub fn with_deadline(mut self, deadline: tokio::time::Instant) -> Self {
        self.deadline = Some(deadline);
        self
    }

    pub(crate) fn check_append(&self) -> Result<()> {
        self.check()?;
        if self.guard == WriteGuard::RequireAtomic {
            return Err(Error::Unsupported);
        }
        Ok(())
    }

    pub fn check(&self) -> Result<()> {
        if self.cancel.is_cancelled() {
            Err(Error::Cancelled)
        } else if self
            .deadline
            .is_some_and(|at| at <= tokio::time::Instant::now())
        {
            Err(Error::Timeout)
        } else {
            Ok(())
        }
    }

    pub fn report(&self, phase: &'static str, done: u64, total: Option<u64>) {
        (self.progress)(phase, done, total);
    }

    pub async fn run<T>(&self, future: impl Future<Output = T>) -> Result<T> {
        self.check()?;
        let deadline = async {
            match self.deadline {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            biased;
            _ = self.cancel.cancelled() => Err(Error::Cancelled),
            _ = deadline => Err(Error::Timeout),
            value = future => Ok(value),
        }
    }
}

/// References are issued by a provider and are never accepted over IPC.
#[derive(Clone, PartialEq, Eq)]
pub struct ObjectRef {
    pub key: String,
    pub locator: String,
}

pub struct Page {
    pub entries: Vec<ObjectRef>,
    pub next: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fingerprint {
    pub length: u64,
    pub sha256: [u8; 32],
}

impl Fingerprint {
    pub fn of_bytes(bytes: &[u8]) -> Self {
        Self {
            length: bytes.len() as u64,
            sha256: Sha256::digest(bytes).into(),
        }
    }

    pub async fn of_file(path: &Path, ctx: &Context) -> Result<Self> {
        ctx.check()?;
        let mut file = tokio::fs::File::open(path).await?;
        let mut buffer = vec![0; 128 * 1024];
        let mut digest = Sha256::new();
        let mut length = 0u64;
        loop {
            let n = ctx.run(file.read(&mut buffer)).await??;
            if n == 0 {
                break;
            }
            length += n as u64;
            digest.update(&buffer[..n]);
        }
        Ok(Self {
            length,
            sha256: digest.finalize().into(),
        })
    }
}

/// A private staged snapshot. The host, never the remote peer, chooses both paths.
pub struct Upload<'a> {
    pub path: &'a Path,
    pub fingerprint: Fingerprint,
    pub operation: Uuid,
}

pub struct NativeReceipt {
    pub object: ObjectRef,
    pub revision: String,
}

/// A provider is bound to one authorized root. Keys are flat, namespaced logical
/// keys, not paths. A write may have succeeded even when its response was lost.
/// No method in the mandatory contract replaces or deletes existing objects.
#[async_trait]
pub trait StorageProvider: Send + Sync {
    fn capabilities(&self, _bytes: u64) -> Capabilities {
        Capabilities::default()
    }
    async fn list(&self, prefix: &str, cursor: Option<&str>, ctx: &Context) -> Result<Page>;
    async fn append(&self, key: &str, upload: &Upload<'_>, ctx: &Context) -> Result<ObjectRef>;
    /// Stream to a private temporary file. Reject responses exceeding limit.
    async fn download(
        &self,
        object: &ObjectRef,
        to: &Path,
        limit: u64,
        ctx: &Context,
    ) -> Result<()>;

    async fn read_revision(
        &self,
        _receipt: &NativeReceipt,
        _to: &Path,
        _limit: u64,
        _ctx: &Context,
    ) -> Result<()> {
        Err(Error::Unsupported)
    }
    async fn write_revision(
        &self,
        _object: &ObjectRef,
        _upload: &Upload<'_>,
        _ctx: &Context,
    ) -> Result<NativeReceipt> {
        Err(Error::Unsupported)
    }
    async fn list_revisions(
        &self,
        _object: &ObjectRef,
        _cursor: Option<&str>,
        _ctx: &Context,
    ) -> Result<Page> {
        Err(Error::Unsupported)
    }
    async fn reconcile_revision(
        &self,
        _operation: Uuid,
        _expected: Fingerprint,
        _ctx: &Context,
    ) -> Result<NativeReceipt> {
        Err(Error::Unsupported)
    }
    async fn restore_as_new(
        &self,
        _receipt: &NativeReceipt,
        _operation: Uuid,
        _ctx: &Context,
    ) -> Result<NativeReceipt> {
        Err(Error::Unsupported)
    }
}

pub(crate) fn scratch(dir: &Path) -> Result<tempfile::TempPath> {
    Ok(tempfile::NamedTempFile::new_in(dir)?.into_temp_path())
}

pub(crate) async fn ensure_dir(path: &Path) -> Result<PathBuf> {
    tokio::fs::create_dir_all(path).await?;
    if !tokio::fs::symlink_metadata(path).await?.is_dir() {
        return Err(Error::Invalid);
    }
    Ok(path.to_owned())
}
