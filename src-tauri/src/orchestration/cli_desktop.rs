//! Keep the installation path and its open object bound to one desktop review.
//! A readable file is not evidence of OS trust or an executable signature.
#[cfg(any(windows, target_os = "macos"))]
use super::{CliBinaryResolution, CliReview};
use super::{OrchestrationError, conflict, unavailable};
#[cfg(any(windows, target_os = "macos"))]
use crate::orchestration::{
    directory_identity::directory_id, local_document::file_identity, picker_input,
};
use sha2::{Digest, Sha256};
#[cfg(any(windows, target_os = "macos"))]
use std::{fs::File, path::Path};
use std::{io::Read, time::SystemTime};

#[cfg(any(target_os = "macos", all(test, target_os = "linux")))]
#[path = "cli_macos.rs"]
mod mac;
#[cfg(target_os = "macos")]
use mac::{open, stamp};

type Result<T> = std::result::Result<T, OrchestrationError>;
const MAX: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Identity {
    parent: String,
    object: String,
    modified: SystemTime,
    changed: i64,
    size: u64,
    #[cfg(target_os = "macos")]
    bundle: mac::Bundle,
}

impl Identity {
    pub(super) fn size(&self) -> u64 {
        self.size
    }

    fn revision(&self, prior: &str) -> String {
        hex::encode(Sha256::digest(format!("{prior}:{self:?}")))
    }
}

#[cfg(windows)]
fn stamp(path: &Path, file: &File) -> Result<Identity> {
    use std::os::windows::fs::MetadataExt;
    let parent = path.parent().ok_or_else(unavailable)?;
    let meta = file.metadata().map_err(|_| unavailable())?;
    // Repeat the offline placeholder check on the actual open handle.
    if !meta.is_file() || !eligible(meta.len(), meta.file_attributes()) {
        return Err(unavailable());
    }
    Ok(Identity {
        parent: directory_id(parent).map_err(|_| unavailable())?,
        object: file_identity(file).map_err(|_| unavailable())?,
        modified: meta.modified().map_err(|_| unavailable())?,
        changed: picker_input::change_time(file).map_err(|_| unavailable())?,
        size: meta.len(),
    })
}

// DIRECTORY, REPARSE_POINT, OFFLINE, RECALL_ON_OPEN, RECALL_ON_DATA_ACCESS.
// Do not require the archive attribute, which can change during backup.
#[cfg(any(windows, test))]
fn eligible(size: u64, attributes: u32) -> bool {
    (1..=MAX).contains(&size) && attributes & (0x10 | 0x400 | 0x1000 | 0x40000 | 0x400000) == 0
}

#[cfg(windows)]
fn open(path: &Path) -> Result<(picker_input::Input, Identity)> {
    if !path.is_absolute() || path.file_name().and_then(|s| s.to_str()) != Some("taomni-cli.exe") {
        return Err(unavailable());
    }
    // Every non-root ancestor is opened without following reparse points
    // or sharing deletes. The regular file itself allows only shared reads.
    let held = picker_input::pinned_input(path, Some(eligible)).map_err(|_| unavailable())?;
    let original = stamp(path, &held.file)?;
    Ok((held, original))
}

#[cfg(any(windows, target_os = "macos"))]
pub(super) fn inspect(path: &Path) -> Result<Identity> {
    open(path).map(|(_, id)| id)
}

#[cfg(any(windows, target_os = "macos"))]
pub(super) fn observation(
    exe: &Path,
    cli: Option<&CliBinaryResolution>,
) -> Option<Result<Identity>> {
    if let Some(cli) = cli {
        return Some(inspect(&cli.path));
    }
    let name = if cfg!(windows) {
        "taomni-cli.exe"
    } else {
        "taomni-cli"
    };
    match exe.with_file_name(name).symlink_metadata() {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        _ => Some(Err(unavailable())),
    }
}

#[cfg(any(windows, target_os = "macos"))]
pub(super) fn review(
    dir: &Path,
    cli: Option<&CliBinaryResolution>,
    generation: &str,
    epoch: u64,
    observed: Result<Identity>,
) -> CliReview {
    let mut reply = super::review(dir, cli.filter(|_| observed.is_ok()), generation, epoch);
    match observed {
        Ok(identity) => {
            #[cfg(target_os = "macos")]
            if identity.bundle.temporary && reply.state == "available" {
                reply.state = "temporary";
            }
            reply.revision = identity.revision(&reply.revision);
            reply.identity = Some(identity);
        }
        Err(_) => {
            reply.revision = hex::encode(Sha256::digest(format!("{}:blocked", reply.revision)));
            reply.execution_issue = Some(if cfg!(windows) {
                "windowsFile"
            } else {
                "macFile"
            });
        }
    }
    reply
}

#[cfg(any(windows, target_os = "macos"))]
pub(super) fn read(
    path: &Path,
    id: &Identity,
    current: &dyn Fn() -> Result<()>,
) -> Result<(String, u64)> {
    let (held, opened) = open(path)?;
    read_exact(&held.file, id, opened, current, || {
        // Inspect both the held object and the current path. Windows
        // additionally denies sharing writes and deletes while held.
        if stamp(path, &held.file)? != *id {
            return Err(conflict());
        }
        inspect(path)
    })
}

fn read_exact(
    mut reader: impl Read,
    approved: &Identity,
    opened: Identity,
    current: &dyn Fn() -> Result<()>,
    recheck: impl FnOnce() -> Result<Identity>,
) -> Result<(String, u64)> {
    if *approved != opened || !(1..=MAX).contains(&opened.size()) {
        return Err(conflict());
    }
    let mut buffer = [0; 64 * 1024];
    let mut hash = Sha256::new();
    let mut total = 0;
    while total < opened.size() {
        current()?;
        let count = (opened.size() - total).min(buffer.len() as u64) as usize;
        reader
            .read_exact(&mut buffer[..count])
            .map_err(|_| unavailable())?;
        hash.update(&buffer[..count]);
        total += count as u64;
    }
    current()?;
    if reader.read(&mut buffer[..1]).map_err(|_| unavailable())? != 0 || recheck()? != opened {
        return Err(conflict());
    }
    Ok((hex::encode(hash.finalize()), total))
}

#[cfg(test)]
#[path = "cli_desktop_tests.rs"]
mod tests;
