//! Live tab session runtime types: resource root, session projection and
//! entry validation shared with `LocalService` operations.
use super::PreviewContext;
use super::grant::{self, FileIdentity, GrantRecord, GrantRoot, LocalSource};
use super::protocol::origin;
use super::transport::Network;
use crate::browser::model::{BrowserError, LOCAL_HTML_LIMIT, LocalPreview, LocalTabSnapshot};
use crate::viewer::ScopedRoot;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

/// Filesystem root of one live resource session.
#[derive(Debug)]
pub(crate) enum SessionRoot {
    /// Regular local/workspace document: pinned parent directory. Siblings
    /// and subdirectories are readable through `ScopedRoot`, nothing else.
    Directory(ScopedRoot),
    /// Temporary copy (`remote-temp` / `mail-attachment`): only this exact
    /// owned file may be requested, never its shared temp parent.
    SingleFile { path: PathBuf, name: String },
}

pub(crate) struct LocalSession {
    pub token: String,
    pub tab_id: String,
    pub owner_window: String,
    pub profile_generation: String,
    pub document_generation: u64,
    pub entry_path: PathBuf,
    pub entry_name: String,
    pub entry_display: String,
    pub entry_identity: FileIdentity,
    pub root: Arc<SessionRoot>,
    pub source: LocalSource,
    pub read_only_reason: Option<String>,
    pub allow_network: bool,
    pub allow_scripts: bool,
    pub proxy_mode: String,
    pub nonce: String,
    pub network: Option<Network>,
}

impl LocalSession {
    pub(crate) fn context(&self) -> PreviewContext {
        PreviewContext::new(
            &self.token,
            &self.nonce,
            self.allow_network,
            self.allow_scripts,
        )
    }

    pub(crate) fn resource_path(&self, relative: &str) -> PathBuf {
        match self.root.as_ref() {
            SessionRoot::Directory(root) => root.path.join(relative),
            SessionRoot::SingleFile { path, .. } => path.clone(),
        }
    }

    pub(crate) fn cancel_network(&self) {
        if let Some(network) = &self.network {
            network.cancel();
        }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalOpened {
    pub tab_id: String,
    pub path: String,
    pub name: String,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_only_reason: Option<String>,
    pub allow_scripts: bool,
    pub allow_network: bool,
    pub proxy_mode: String,
    pub document_generation: u64,
    pub preview: LocalPreview,
}

impl LocalOpened {
    /// Projection core can assign to `tab.local` (`needsOpen: false`).
    pub fn tab_snapshot(&self) -> LocalTabSnapshot {
        LocalTabSnapshot {
            path: self.path.clone(),
            name: self.name.clone(),
            read_only_reason: self.read_only_reason.clone(),
            allow_scripts: self.allow_scripts,
            allow_network: self.allow_network,
            preview: Some(self.preview.clone()),
            needs_open: false,
            document_generation: self.document_generation,
            source: self.source.clone(),
            proxy_mode: Some(self.proxy_mode.clone()),
        }
    }
}

pub(crate) fn opened_from_session(session: &LocalSession) -> LocalOpened {
    let url_root = format!("{}/{}/", origin(), session.token);
    let url = format!("{}{}", url_root, urlencoding::encode(&session.entry_name));
    LocalOpened {
        tab_id: session.tab_id.clone(),
        path: session.entry_display.clone(),
        name: session.entry_name.clone(),
        source: session.source.as_str().into(),
        read_only_reason: session.read_only_reason.clone(),
        allow_scripts: session.allow_scripts,
        allow_network: session.allow_network,
        proxy_mode: session.proxy_mode.clone(),
        document_generation: session.document_generation,
        preview: LocalPreview {
            url,
            token: session.token.clone(),
            allow_network: session.allow_network,
            proxy_mode: session.proxy_mode.clone(),
        },
    }
}

pub(crate) fn build_root(record: &GrantRecord) -> Result<SessionRoot, BrowserError> {
    match &record.root {
        GrantRoot::Directory { parent } => {
            let scoped =
                ScopedRoot::new(parent).map_err(|error| grant::map_access_error(&error))?;
            Ok(SessionRoot::Directory(scoped))
        }
        GrantRoot::SingleFile => Ok(SessionRoot::SingleFile {
            path: record.canonical_path.clone(),
            name: record.name.clone(),
        }),
    }
}

/// Re-validate that the entry file is still a readable regular HTML file at
/// the pinned location, owned as a temp copy when applicable. When `expected`
/// is supplied the metadata identity must still match; `reload` passes `None`
/// and adopts the newly saved version.
pub(crate) fn verify_entry(
    root: &SessionRoot,
    name: &str,
    expected: Option<&FileIdentity>,
) -> Result<FileIdentity, BrowserError> {
    let metadata = match root {
        SessionRoot::Directory(scoped) => {
            // Traverse the pinned root by descriptor; never re-resolve the
            // root path, so renaming the root directory keeps the capability
            // pinned while a swapped leaf symlink is rejected by no-follow.
            let file = scoped
                .open(name)
                .map_err(|error| grant::map_access_error(&error))?;
            let metadata = file
                .metadata()
                .map_err(|error| grant::map_io_error(&error))?;
            if !metadata.is_file() {
                return Err(grant::policy("not-regular"));
            }
            metadata
        }
        SessionRoot::SingleFile { path, name: stored } => {
            if stored.as_str() != name {
                return Err(grant::policy("invalid-name"));
            }
            let leaf = fs::symlink_metadata(path).map_err(|error| grant::map_io_error(&error))?;
            if grant::is_link_like(&leaf) {
                return Err(grant::policy("symlink"));
            }
            if !leaf.is_file() {
                return Err(grant::policy("not-regular"));
            }
            let canonical = path
                .canonicalize()
                .map_err(|error| grant::map_io_error(&error))?;
            if &canonical != path {
                return Err(grant::policy("symlink"));
            }
            if !crate::viewer::is_owned_temp(path) {
                return Err(grant::policy("temp-not-owned"));
            }
            let display = crate::viewer::paths::display(path);
            let (_opened, file, _) = crate::viewer::open_regular(&display)
                .map_err(|error| grant::map_access_error(&error))?;
            file.metadata()
                .map_err(|error| grant::map_io_error(&error))?
        }
    };
    if metadata.len() > LOCAL_HTML_LIMIT {
        return Err(grant::too_large("html-too-large"));
    }
    let identity = FileIdentity::from_metadata(&metadata);
    if let Some(expected) = expected
        && &identity != expected
    {
        return Err(grant::source_changed());
    }
    Ok(identity)
}
