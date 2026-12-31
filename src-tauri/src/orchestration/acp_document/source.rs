//! The picker never grants a directory. Reopen one exact local file below
//! the recorded project and reject aliases, additional links and replacements.
use super::{Result, denied, stale};
use crate::orchestration::{
    directory_identity::directory_id,
    executor::EphemeralSecretFilter,
    local_document::file_identity,
    search_projection::{restricted, sensitive_name},
};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::Read,
    path::{Component, Path, PathBuf},
    time::SystemTime,
};
use zeroize::Zeroizing;

pub(super) const LIMIT: usize = 16 * 1024;
pub(super) const TYPES: &[&str] = &[
    "txt", "md", "rs", "py", "ts", "tsx", "js", "go", "c", "h", "cpp",
];

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Source {
    pub(super) root_id: String,
    pub relative: String,
    pub(super) identity: String,
    modified: SystemTime,
    pub digest: String,
}

use crate::orchestration::picker_input::{self, normal};

pub(super) fn validate_root(root: &Path, profile: &Path) -> Result<()> {
    picker_input::validate_root(root, profile).map_err(|_| denied())
}
pub(super) fn normalized(path: &Path) -> Result<PathBuf> {
    picker_input::normalized(path).map_err(|_| denied())
}
fn input(root: &Path, selected: &Path) -> Result<picker_input::Input> {
    picker_input::input(root, selected).map_err(|_| denied())
}

fn relative(root: &Path, selected: &Path, types: &[&str]) -> Result<String> {
    let relative = selected.strip_prefix(root).map_err(|_| denied())?;
    let mut parts = Vec::new();
    for part in relative.components() {
        let Component::Normal(name) = part else {
            return Err(denied());
        };
        parts.push(name.to_str().filter(|s| normal(s)).ok_or_else(denied)?);
    }
    let name = parts.join("/");
    if name.len() > 512
        || parts.len() > 16
        || sensitive_name(&name)
        || !name
            .rsplit_once('.')
            .is_some_and(|(_, ext)| types.contains(&ext))
        || restricted(&name, &EphemeralSecretFilter::new(0, vec![]))
    {
        return Err(denied());
    }
    Ok(name)
}

fn stamp(file: &File) -> Result<(String, SystemTime, usize)> {
    let meta = file.metadata().map_err(|_| denied())?;
    if !meta.is_file() || !(1..=LIMIT as u64).contains(&meta.len()) {
        return Err(denied());
    }
    Ok((
        file_identity(file).map_err(|_| denied())?,
        meta.modified().map_err(|_| denied())?,
        meta.len() as usize,
    ))
}

impl Source {
    pub(super) fn capture(
        root: &Path,
        profile: &Path,
        selected: &Path,
        epoch: u64,
    ) -> Result<(Self, Zeroizing<String>)> {
        Self::capture_bounded(root, profile, selected, epoch, LIMIT, TYPES)
    }

    pub(super) fn capture_bounded(
        root: &Path,
        profile: &Path,
        selected: &Path,
        epoch: u64,
        limit: usize,
        types: &[&str],
    ) -> Result<(Self, Zeroizing<String>)> {
        if !(1..=LIMIT).contains(&limit) {
            return Err(denied());
        }
        validate_root(root, profile)?;
        let name = relative(&normalized(root)?, &normalized(selected)?, types)?;
        let path = root.join(&name);
        let root_id = directory_id(root).map_err(|_| denied())?;
        let opened = input(root, &path)?;
        let before = stamp(&opened.file)?;
        if before.2 > limit {
            return Err(denied());
        }
        let mut text = Zeroizing::new(String::with_capacity(before.2));
        (&opened.file)
            .take((limit + 1) as u64)
            .read_to_string(&mut text)
            .map_err(|_| denied())?;
        if text.len() != before.2
            || text.trim().is_empty()
            || text
                .chars()
                .any(|c| matches!(c, '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}'))
            || text.replace("\r\n", "\n").contains('\r')
            || restricted(&text, &EphemeralSecretFilter::new(epoch, vec![]))
            || before != stamp(&opened.file)?
            || before != stamp(&input(root, &path)?.file)?
            || root_id != directory_id(root).map_err(|_| denied())?
        {
            return Err(denied());
        }
        let source = Self {
            relative: name,
            root_id,
            identity: before.0,
            modified: before.1,
            digest: hex::encode(Sha256::digest(text.as_bytes())),
        };
        Ok((source, text))
    }

    pub(super) fn read(
        &self,
        root: &Path,
        profile: &Path,
        epoch: u64,
    ) -> Result<Zeroizing<String>> {
        self.read_bounded(root, profile, epoch, LIMIT)
    }

    pub(super) fn read_bounded(
        &self,
        root: &Path,
        profile: &Path,
        epoch: u64,
        limit: usize,
    ) -> Result<Zeroizing<String>> {
        self.read_types(root, profile, epoch, limit, TYPES)
    }

    pub(super) fn read_types(
        &self,
        root: &Path,
        profile: &Path,
        epoch: u64,
        limit: usize,
        types: &[&str],
    ) -> Result<Zeroizing<String>> {
        let (latest, text) = Self::capture_bounded(
            root,
            profile,
            &root.join(&self.relative),
            epoch,
            limit,
            types,
        )?;
        if self != &latest {
            return Err(stale());
        }
        Ok(text)
    }
}
