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
    root_id: String,
    pub relative: String,
    identity: String,
    modified: SystemTime,
    pub digest: String,
}

struct Input {
    file: File,
    #[cfg(windows)]
    _parents: Vec<File>,
}

fn normal(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 160
        && !name.starts_with(['.', ' '])
        && !name.ends_with(['.', ' '])
        && !name
            .chars()
            .any(|c| c.is_control() || r#"/\:*?"<>|"#.contains(c))
        && !matches!(
            name.split('.')
                .next()
                .unwrap()
                .to_ascii_uppercase()
                .as_str(),
            "CON"
                | "AUX"
                | "PRN"
                | "NUL"
                | "CONIN$"
                | "CONOUT$"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        )
}

fn relative(root: &Path, selected: &Path) -> Result<String> {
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
            .is_some_and(|(_, ext)| TYPES.contains(&ext))
        || restricted(&name, &EphemeralSecretFilter::new(0, vec![]))
    {
        return Err(denied());
    }
    Ok(name)
}

#[cfg(windows)]
fn drive(path: &Path) -> Result<()> {
    use std::path::Prefix;
    use winapi::um::fileapi::GetDriveTypeW;
    let Some(Component::Prefix(p)) = path.components().next() else {
        return Err(denied());
    };
    let (Prefix::Disk(c) | Prefix::VerbatimDisk(c)) = p.kind() else {
        return Err(denied());
    };
    let volume = [c as u16, b':' as u16, b'\\' as u16, 0];
    // SAFETY: volume is a terminated drive root and lives through the call.
    if !path.is_absolute() || unsafe { GetDriveTypeW(volume.as_ptr()) } != 3 {
        return Err(denied());
    }
    Ok(())
}

#[cfg(windows)]
fn parents(path: &Path) -> Result<Vec<File>> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    drive(path)?;
    let mut pins = Vec::new();
    for dir in path
        .ancestors()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .skip(1)
    {
        let handle = std::fs::OpenOptions::new()
            .access_mode(0x80) // FILE_READ_ATTRIBUTES
            .share_mode(3) // no FILE_SHARE_DELETE
            .custom_flags(0x0200_0000 | 0x0020_0000) // BACKUP_SEMANTICS | OPEN_REPARSE_POINT
            .open(dir)
            .map_err(|_| denied())?;
        if handle.metadata().map_err(|_| denied())?.file_attributes() & 0x410 != 0x10 {
            return Err(denied());
        }
        pins.push(handle);
    }
    Ok(pins)
}

#[cfg(windows)]
fn input(_root: &Path, selected: &Path) -> Result<Input> {
    use std::os::windows::fs::OpenOptionsExt;
    let pins = parents(selected.parent().ok_or_else(denied)?)?;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .custom_flags(0x0020_0000)
        .open(selected)
        .map_err(|_| denied())?;
    file_identity(&file).map_err(|_| denied())?;
    Ok(Input {
        file,
        _parents: pins,
    })
}

#[cfg(unix)]
fn input(root: &Path, selected: &Path) -> Result<Input> {
    let file =
        crate::orchestration::usage_scan_io::open_log(root, selected).map_err(|_| denied())?;
    #[cfg(target_os = "macos")]
    local(&file)?;
    Ok(Input { file })
}

#[cfg(target_os = "macos")]
fn local(file: &File) -> Result<()> {
    use std::os::fd::AsRawFd;
    let mut fs = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: the descriptor is owned, and only success initializes the output.
    if unsafe { libc::fstatfs(file.as_raw_fd(), fs.as_mut_ptr()) } != 0
        || unsafe { fs.assume_init() }.f_flags & libc::MNT_LOCAL as u32 == 0
    {
        return Err(denied());
    }
    Ok(())
}

#[cfg(not(any(windows, unix)))]
fn input(_: &Path, _: &Path) -> Result<Input> {
    Err(denied())
}

pub(super) fn normalized(path: &Path) -> Result<PathBuf> {
    #[cfg(windows)]
    {
        drive(path)?;
        let value = path.to_str().ok_or_else(denied)?;
        return Ok(PathBuf::from(
            value.trim_start_matches(r"\\?\").replace('/', "\\"),
        ));
    }
    #[cfg(not(windows))]
    Ok(path.to_owned())
}

pub(super) fn validate_root(root: &Path, profile: &Path) -> Result<()> {
    if !root.is_absolute()
        || root.parent().is_none()
        || root.components().count() > 48
        || root
            .components()
            .any(|c| matches!(c, Component::CurDir | Component::ParentDir))
    {
        return Err(denied());
    }
    #[cfg(windows)]
    let _pins = parents(root)?;
    let actual = root.canonicalize().map_err(|_| denied())?;
    let private = profile.canonicalize().map_err(|_| denied())?;
    let fold = |path: &Path| -> Result<PathBuf> {
        let path = normalized(path)?;
        Ok(PathBuf::from(
            path.to_str().ok_or_else(denied)?.to_lowercase(),
        ))
    };
    if normalized(&actual)? != normalized(root)?
        || fold(&actual)?.starts_with(fold(&private)?)
        || fold(&private)?.starts_with(fold(&actual)?)
        || !actual.is_dir()
    {
        return Err(denied());
    }
    #[cfg(target_os = "macos")]
    local(&File::open(root).map_err(|_| denied())?)?;
    Ok(())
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
        validate_root(root, profile)?;
        let name = relative(&normalized(root)?, &normalized(selected)?)?;
        let path = root.join(&name);
        let root_id = directory_id(root).map_err(|_| denied())?;
        let opened = input(root, &path)?;
        let before = stamp(&opened.file)?;
        let mut text = Zeroizing::new(String::with_capacity(before.2));
        (&opened.file)
            .take((LIMIT + 1) as u64)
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
        let (latest, text) = Self::capture(root, profile, &root.join(&self.relative), epoch)?;
        if self != &latest {
            return Err(stale());
        }
        Ok(text)
    }
}
