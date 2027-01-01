//! Feishu Drive transport. One instance per authorized root, never the user's
//! backup artifact. The caller supplies its shared credential refresh service.
mod download;
mod http;
#[cfg(test)]
mod tests;
mod upload;

use crate::{
    Capabilities, Context, Error, Fingerprint, ObjectRef, Page, Result, StorageProvider, Upload,
    provider::ensure_dir,
};
use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use zeroize::Zeroizing;

const DRIVE: &str = "https://open.feishu.cn/open-apis/drive/v1";
const SMALL_LIMIT: u64 = 20 * 1024 * 1024;

#[async_trait]
pub trait Authorization: Send + Sync {
    /// Refresh once if a request was explicitly rejected. Implementations
    /// serialize refreshes with the other consumers of this same connection.
    async fn token(&self, rejected: Option<&str>, ctx: &Context) -> Result<Zeroizing<String>>;
}

pub struct Feishu {
    client: Client,
    authorization: Arc<dyn Authorization>,
    root: String,
    work: PathBuf,
    base: String,
    small_limit: u64,
}

#[derive(Deserialize)]
struct Entry {
    token: String,
    name: String,
    #[serde(rename = "type")]
    kind: String,
    parent_token: Option<String>,
}

#[derive(Deserialize)]
struct Listing {
    files: Vec<Entry>,
    has_more: bool,
    next_page_token: Option<String>,
    page_token: Option<String>,
}

#[derive(Serialize)]
pub struct Folder {
    pub token: String,
    pub name: String,
}

fn valid_token(token: &str) -> bool {
    !token.is_empty()
        && token.len() <= 256
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn validate_key(key: &str) -> Result<()> {
    if key.is_empty()
        || key.len() > 255
        || key == "."
        || key == ".."
        || key
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\'))
    {
        Err(Error::Invalid)
    } else {
        Ok(())
    }
}

impl Feishu {
    /// Use the host's redirect-disabled, proxy-resolved client. The empty root
    /// is only for browsing or explicitly creating a storage folder.
    pub async fn new(
        client: Client,
        authorization: Arc<dyn Authorization>,
        root: String,
        work: &Path,
    ) -> Result<Self> {
        if !root.is_empty() && !valid_token(&root) {
            return Err(Error::Invalid);
        }
        let work = ensure_dir(work).await?;
        Ok(Self {
            client,
            authorization,
            root,
            work,
            base: DRIVE.into(),
            small_limit: SMALL_LIMIT,
        })
    }

    /// Debug-only bridge for the isolated desktop QA profile. No hostname,
    /// path, external domain or raw endpoint can be selected by a renderer.
    #[cfg(debug_assertions)]
    pub fn with_qa_loopback(mut self, port: u16) -> Result<Self> {
        if port == 0 {
            return Err(Error::Invalid);
        }
        self.base = format!("http://127.0.0.1:{port}/drive/v1");
        Ok(self)
    }

    fn state_path(&self, kind: &str, key: &str) -> PathBuf {
        let binding = format!("{}:{kind}:{key}", self.root);
        self.work.join(hex::encode(
            Fingerprint::of_bytes(binding.as_bytes()).sha256,
        ))
    }

    async fn page(
        &self,
        cursor: Option<&str>,
        ctx: &Context,
    ) -> Result<(Vec<Entry>, Option<String>)> {
        let data = self
            .json(
                || {
                    self.client.get(format!("{}/files", self.base)).query(&[
                        ("folder_token", self.root.as_str()),
                        ("page_size", "200"),
                        ("page_token", cursor.unwrap_or_default()),
                    ])
                },
                true,
                ctx,
            )
            .await?;
        let listing: Listing = serde_json::from_value(data).map_err(|_| Error::Integrity)?;
        let next = if listing.has_more {
            let token = listing
                .next_page_token
                .or(listing.page_token)
                .filter(|s| !s.is_empty() && s.len() <= 4096)
                .ok_or(Error::Integrity)?;
            Some(token)
        } else {
            None
        };
        if listing.files.iter().any(|e| {
            !valid_token(&e.token)
                || (!self.root.is_empty()
                    && e.parent_token.as_ref().is_some_and(|p| p != &self.root))
        }) {
            return Err(Error::Integrity);
        }
        Ok((listing.files, next))
    }

    pub async fn folders(&self, ctx: &Context) -> Result<Vec<Folder>> {
        let mut out = Vec::new();
        let mut cursor = None;
        let mut seen = std::collections::HashSet::new();
        loop {
            let (entries, next) = self.page(cursor.as_deref(), ctx).await?;
            out.extend(
                entries
                    .into_iter()
                    .filter(|e| e.kind == "folder")
                    .map(|e| Folder {
                        token: e.token,
                        name: e.name,
                    }),
            );
            let Some(next) = next else { return Ok(out) };
            if !seen.insert(next.clone()) || seen.len() > 500 {
                return Err(Error::Limit);
            }
            cursor = Some(next);
        }
    }

    /// Explicit user action. Never re-create a missing root for an old binding.
    pub async fn create_folder(&self, name: &str, ctx: &Context) -> Result<Folder> {
        ctx.check_append()?;
        validate_key(name)?;
        if self.folders(ctx).await?.iter().any(|f| f.name == name) {
            return Err(Error::NameConflict);
        }
        let value = self
            .json(
                || {
                    self.client
                        .post(format!("{}/files/create_folder", self.base))
                        .json(&json!({"folder_token":self.root,"name":name}))
                },
                false,
                ctx,
            )
            .await?;
        let token = value["token"]
            .as_str()
            .filter(|t| valid_token(t))
            .ok_or(Error::Unknown)?;
        Ok(Folder {
            token: token.into(),
            name: name.into(),
        })
    }
}

#[async_trait]
impl StorageProvider for Feishu {
    fn capabilities(&self, bytes: u64) -> Capabilities {
        Capabilities {
            resumable_upload: bytes > self.small_limit,
            resumable_download: true,
            ..Default::default()
        }
    }

    async fn list(&self, prefix: &str, cursor: Option<&str>, ctx: &Context) -> Result<Page> {
        if self.root.is_empty() {
            return Err(Error::Permission);
        }
        let (entries, next) = self.page(cursor, ctx).await?;
        let mut objects = Vec::new();
        for entry in entries.into_iter().filter(|e| e.name.starts_with(prefix)) {
            if entry.kind != "file" {
                return Err(Error::Ambiguous);
            }
            objects.push(ObjectRef {
                key: entry.name,
                locator: entry.token,
            });
        }
        Ok(Page {
            entries: objects,
            next,
        })
    }

    async fn append(&self, key: &str, upload: &Upload<'_>, ctx: &Context) -> Result<ObjectRef> {
        if self.root.is_empty() {
            return Err(Error::Permission);
        }
        ctx.check_append()?;
        validate_key(key)?;
        let response = self.upload_file(key, upload, None, ctx).await?;
        Ok(ObjectRef {
            key: key.to_owned(),
            locator: response.token,
        })
    }

    async fn download(
        &self,
        object: &ObjectRef,
        to: &Path,
        limit: u64,
        ctx: &Context,
    ) -> Result<()> {
        if self.root.is_empty() || !valid_token(&object.locator) {
            return Err(Error::Permission);
        }
        self.download_file(object, None, to, limit, ctx).await
    }
}

mod probe;
pub use probe::ProbeReport;

fn lock(path: &Path) -> Result<std::fs::File> {
    // Keep a bounded number of locks in a private per-profile directory.
    let stripe = &path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(Error::Invalid)?[..2];
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(path.with_file_name(format!("transfer-{stripe}.lock")))?;
    lock.try_lock().map_err(|_| Error::Local)?;
    Ok(lock)
}
