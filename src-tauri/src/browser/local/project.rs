//! Directory grants are physical, local, recursive, read-only capabilities.
//! Only the trusted native picker can propose a path. Scoped file opens remain
//! relative to the approved handle, not a later pathname with the same spelling.
use super::{
    grant::{self, FileIdentity},
    runtime::SessionRoot,
};
use crate::{
    browser::{crypto, model::BrowserError, paths},
    runtime::paths::ProfilePaths,
    viewer::ScopedRoot,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
};
const FILE: &str = "local-project-grants-v1.sealed";
const MAX: u64 = 512 * 1024;
const COUNT: usize = 128;
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Authority {
    pub(super) id: String,
    path: PathBuf,
    volume: u64,
    object: u64,
    pub(super) since: u64,
    pub(super) remember: bool,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: String,
    pub path: String,
    pub since: u64,
    pub remembered: bool,
}
fn denied() -> BrowserError {
    grant::policy("project-directory-not-authorized")
}
fn storage() -> BrowserError {
    BrowserError::storage("project-grants-storage")
}
fn safe_root(paths: &ProfilePaths, raw: &Path) -> Result<ScopedRoot, BrowserError> {
    if !raw.is_absolute()
        || raw
            .to_str()
            .is_none_or(|s| s.len() > 4096 || s.chars().any(char::is_control))
        || raw
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
    {
        return Err(denied());
    }
    #[cfg(windows)]
    if matches!(raw.components().next(),Some(Component::Prefix(p)) if !matches!(p.kind(),std::path::Prefix::Disk(_)|std::path::Prefix::VerbatimDisk(_)))
    {
        return Err(denied());
    }
    let canonical = raw.canonicalize().map_err(|_| denied())?;
    // Refuse symlink/reparse components, home/volume roots, application data
    // and their ancestors. A selected project under the home remains valid.
    if canonical.parent().and_then(Path::parent).is_none()
        || dirs::home_dir()
            .and_then(|p| p.canonicalize().ok())
            .is_some_and(|p| p.starts_with(&canonical))
    {
        return Err(denied());
    }
    for p in [&paths.data, &paths.config, &paths.cache, &paths.plugins] {
        let bound = p.canonicalize().unwrap_or_else(|_| p.clone());
        if canonical.starts_with(&bound) || bound.starts_with(&canonical) {
            return Err(denied());
        }
    }
    for anc in raw.ancestors().filter(|p| p.parent().is_some()) {
        let m = fs::symlink_metadata(anc).map_err(|_| denied())?;
        if !m.is_dir()
            || grant::is_link_like(&m)
            || anc
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with('.'))
        {
            return Err(denied());
        }
    }
    let scoped = ScopedRoot::new(&canonical).map_err(|_| denied())?;
    if scoped.path != canonical {
        return Err(denied());
    }
    Ok(scoped)
}
impl Authority {
    pub(crate) fn pick(
        paths: &ProfilePaths,
        p: &Path,
        remember: bool,
    ) -> Result<Self, BrowserError> {
        if remember && paths.private_browser() {
            return Err(denied());
        }
        let dir = safe_root(paths, p)?;
        let m = dir.directory_handle().metadata().map_err(|_| denied())?;
        let (volume, object) = grant::object_key(dir.directory_handle(), &m)?;
        Ok(Self {
            id: uuid::Uuid::new_v4().simple().to_string(),
            path: dir.path,
            volume,
            object,
            since: crate::browser::store::now_ms(),
            remember,
        })
    }
    pub(crate) fn row(&self) -> Row {
        Row {
            id: self.id.clone(),
            path: crate::viewer::paths::display(&self.path),
            since: self.since,
            remembered: self.remember,
        }
    }
    pub(super) fn reopen(&self, paths: &ProfilePaths) -> Result<ScopedRoot, BrowserError> {
        let d = safe_root(paths, &self.path)?;
        let m = d.directory_handle().metadata().map_err(|_| denied())?;
        if grant::object_key(d.directory_handle(), &m)? != (self.volume, self.object) {
            return Err(denied());
        }
        Ok(d)
    }
    pub(super) fn root(
        &self,
        paths: &ProfilePaths,
        file: &Path,
        identity: &FileIdentity,
    ) -> Result<SessionRoot, BrowserError> {
        let dir = self.reopen(paths)?;
        let rel = file
            .strip_prefix(&dir.path)
            .map_err(|_| denied())?
            .components()
            .map(|p| match p {
                Component::Normal(n) => n.to_str().ok_or_else(denied),
                _ => Err(denied()),
            })
            .collect::<Result<Vec<_>, _>>()?
            .join("/");
        let f = dir.open(&rel).map_err(|_| denied())?;
        if &FileIdentity::from_open(&f)? != identity {
            return Err(denied());
        }
        Ok(SessionRoot::Project {
            scope: self.clone(),
            dir,
            entry: rel,
        })
    }
}
pub(super) fn load(paths: &ProfilePaths) -> Result<Vec<Authority>, BrowserError> {
    if paths.private_browser() {
        return Ok(vec![]);
    }
    let dir = paths::private_dir(paths);
    if !paths::ensure_beneath(&paths.data, &dir, false)? {
        return Ok(vec![]);
    }
    let file = dir.join(FILE);
    match fs::symlink_metadata(&file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Ok(m) if m.is_file() && !grant::is_link_like(&m) && m.len() <= MAX => {}
        _ => return Err(storage()),
    }
    let mut sealed = Vec::new();
    crate::plugin::data_contract::open_regular(&file)
        .map_err(|_| storage())?
        .take(MAX + 1)
        .read_to_end(&mut sealed)
        .map_err(|_| storage())?;
    if sealed.len() as u64 > MAX {
        return Err(storage());
    }
    let rows: Vec<Authority> = serde_json::from_slice(&crypto::open_bytes(paths, FILE, &sealed)?)
        .map_err(|_| storage())?;
    if rows.len() > COUNT
        || rows
            .iter()
            .any(|r| !r.remember || r.id.len() != 32 || !r.path.is_absolute() || r.object == 0)
    {
        return Err(storage());
    }
    Ok(rows)
}
pub(super) fn save(paths: &ProfilePaths, rows: &[Authority]) -> Result<(), BrowserError> {
    if paths.private_browser() || rows.len() > COUNT {
        return Err(denied());
    }
    let plain = serde_json::to_vec(rows).map_err(|_| storage())?;
    if plain.len() as u64 > MAX - 256 {
        return Err(storage());
    }
    let bytes = crypto::seal_bytes(paths, FILE, &plain)?;
    let dir = paths::ensure_private_dir(paths, None)?;
    crate::browser::download::write_private_atomic(&dir, FILE, &bytes)
}
pub(super) fn remembered_for(
    paths: &ProfilePaths,
    file: &Path,
    id: &FileIdentity,
) -> Result<Option<SessionRoot>, BrowserError> {
    let rows = load(paths)?;
    // If an approved directory moved or was replaced, fall back to declared
    // assets; never open a replacement or inherit a broader remembered grant.
    Ok(rows
        .iter()
        .filter(|r| file.starts_with(&r.path))
        .max_by_key(|r| r.path.components().count())
        .and_then(|r| r.root(paths, file, id).ok()))
}
