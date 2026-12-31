//! One local regular file from the native picker. Validation binds the
//! original parent, object identity, change stamp and complete digest.
use super::*;
use crate::orchestration::{
    directory_identity::directory_id,
    executor::EphemeralSecretFilter,
    local_document::file_identity,
    picker_input,
    search_projection::{restricted, sensitive_name},
};
use sha2::{Digest, Sha256};
use std::{fs::File, io::Read, sync::LazyLock, time::SystemTime};
use zeroize::Zeroizing;

#[cfg(windows)]
fn change_time(file: &File) -> Result<i64> {
    use std::{
        ffi::c_void,
        os::windows::io::{AsRawHandle, RawHandle},
    };
    #[repr(C)]
    struct Basic {
        created: i64,
        accessed: i64,
        written: i64,
        changed: i64,
        attributes: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandleEx(
            handle: RawHandle,
            class: i32,
            info: *mut c_void,
            bytes: u32,
        ) -> i32;
    }
    let mut info = std::mem::MaybeUninit::<Basic>::uninit();
    // SAFETY: this owned descriptor remains live for the synchronous
    // FileBasicInfo call and the output buffer has its exact ABI size.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            0,
            info.as_mut_ptr().cast(),
            size_of::<Basic>() as u32,
        )
    };
    if ok == 0 {
        return Err(denied());
    }
    // SAFETY: the complete structure was initialized on success.
    let stamp = unsafe { info.assume_init() }.changed;
    (stamp > 0).then_some(stamp).ok_or_else(denied)
}

#[derive(PartialEq, Eq)]
pub(super) struct Object {
    parent: String,
    file: String,
    modified: SystemTime,
    pub(super) size: u64,
    #[cfg(unix)]
    changed: (i64, i64),
    #[cfg(windows)]
    changed: i64,
}

fn stamp(parent: &Path, file: &File) -> Result<Object> {
    #[cfg(target_os = "linux")]
    picker_input::local_descriptor(file).map_err(|_| denied())?;
    let m = file.metadata().map_err(|_| denied())?;
    if !m.is_file() || !(1..=viewer::MAX_FILE as u64).contains(&m.len()) {
        return Err(denied());
    }
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    #[cfg(unix)]
    // SAFETY: geteuid only reads the current process's effective user.
    if m.nlink() != 1 || m.mode() & 0o022 != 0 || m.uid() != unsafe { libc::geteuid() } {
        return Err(denied());
    }
    Ok(Object {
        parent: directory_id(parent).map_err(|_| denied())?,
        file: file_identity(file).map_err(|_| denied())?,
        modified: m.modified().map_err(|_| denied())?,
        size: m.len(),
        #[cfg(unix)]
        changed: (m.ctime(), m.ctime_nsec()),
        #[cfg(windows)]
        changed: change_time(file)?,
    })
}

pub(super) fn permitted(text: &str, epoch: u64) -> bool {
    static PRIVATE: LazyLock<regex::RegexSet> = LazyLock::new(|| {
        regex::RegexSet::new([
            r"(?i)@|＠|://|www\.|[<>＜＞]|[\p{Cf}\p{Zl}\p{Zp}]",
            r"(?i)\b(?:password|passcode|passphrase|credential|token|bearer|secret)\b",
            r"(?i)(?:api|private|access)[ _-]?key|密码|验证码|口令|密钥|令牌",
            r"(?i)[a-z0-9_+=/-]{24}|\p{N}{8}",
        ])
        .expect("fixed workbook privacy exclusions")
    });
    !text.chars().any(char::is_control)
        && !PRIVATE.is_match(text)
        && !restricted(text, &EphemeralSecretFilter::new(epoch, vec![]))
}

pub(super) struct Source {
    path: PathBuf,
    object: Object,
    pub name: String,
    pub digest: String,
    pub kind: Format,
    pub sheets: Vec<viewer::Sheet>,
    pub tables: Vec<viewer::word::Table>,
}

pub(super) type Snapshot = (Object, Zeroizing<Vec<u8>>, String);
pub(super) fn observe(profile: &Path, path: &Path, live: &dyn Fn() -> bool) -> Result<Snapshot> {
    let root = path.parent().ok_or_else(denied)?;
    picker_input::validate_root(root, profile).map_err(|_| denied())?;
    let fold = |p: &Path| -> Result<PathBuf> {
        let normalized = picker_input::normalized(p).map_err(|_| denied())?;
        Ok(PathBuf::from(
            normalized.to_str().ok_or_else(denied)?.to_lowercase(),
        ))
    };
    if let Some(cache) = crate::resolved_cache_dir() {
        if fold(path)?.starts_with(fold(&cache.join("taomni"))?) {
            return Err(denied());
        }
    }
    let input = picker_input::input(root, path).map_err(|_| denied())?;
    let before = stamp(root, &input.file)?;
    let mut reader = &input.file;
    let mut raw = Zeroizing::new(vec![0u8; before.size as usize]);
    for chunk in raw.chunks_mut(32768) {
        if !live() {
            return Err(denied());
        }
        reader.read_exact(chunk).map_err(|_| denied())?;
    }
    if !live()
        || reader.read(&mut [0u8; 1]).map_err(|_| denied())? != 0
        || stamp(root, &input.file)? != before
    {
        return Err(denied());
    }
    let digest = hex::encode(Sha256::digest(raw.as_slice()));
    let reopened = picker_input::input(root, path).map_err(|_| denied())?;
    if !live() || stamp(root, &reopened.file)? != before {
        return Err(denied());
    }
    Ok((before, raw, digest))
}

pub(super) fn unchanged(path: &Path, object: &Object) -> Result<()> {
    let root = path.parent().ok_or_else(denied)?;
    let live = picker_input::input(root, path).map_err(|_| denied())?;
    if &stamp(root, &live.file)? != object {
        return Err(denied());
    }
    Ok(())
}

impl Source {
    pub(super) fn choose(
        profile: &Path,
        input: Selection,
        epoch: u64,
        live: &dyn Fn() -> bool,
    ) -> Result<Self> {
        Self::choose_kind(profile, input, epoch, live, Format::Workbook)
    }

    pub(super) fn choose_kind(
        profile: &Path,
        input: Selection,
        epoch: u64,
        live: &dyn Fn() -> bool,
        kind: Format,
    ) -> Result<Self> {
        let (path, qa) = match input {
            Selection::Native(path) => (path, false),
            Selection::Sample(path) => (path, true),
        };
        let name = path
            .file_name()
            .and_then(|v| v.to_str())
            .ok_or_else(denied)?;
        if !picker_input::normal(name)
            || !name.to_ascii_lowercase().ends_with(kind.extension())
            || name.starts_with("~$")
            || sensitive_name(name)
            || !permitted(name, epoch)
        {
            return Err(denied());
        }
        let (object, bytes, digest) = observe(profile, &path, live)?;
        if qa && (object.size, digest.as_str()) != kind.sample() {
            return Err(denied());
        }
        let (sheets, tables) = match kind {
            Format::Workbook => (
                viewer::inspect(&bytes, live).map_err(|_| denied())?,
                Vec::new(),
            ),
            Format::WordTable => (
                Vec::new(),
                viewer::word::inspect(&bytes, live).map_err(|_| denied())?,
            ),
        };
        if sheets.iter().any(|sheet| !permitted(&sheet.name, epoch)) {
            return Err(denied());
        }
        Ok(Self {
            name: name.to_owned(),
            path,
            object,
            digest,
            kind,
            sheets,
            tables,
        })
    }

    // Use the same descriptor checks after a full reread, immediately
    // before publishing or claiming a separately reviewed public range.
    pub(super) fn same_object(&self) -> Result<()> {
        unchanged(&self.path, &self.object)
    }

    pub(super) fn size(&self) -> u64 {
        self.object.size
    }

    pub(super) fn read(
        &self,
        profile: &Path,
        live: &dyn Fn() -> bool,
    ) -> Result<Zeroizing<Vec<u8>>> {
        let (actual, bytes, digest) = observe(profile, &self.path, live)?;
        if actual != self.object || digest != self.digest {
            return Err(denied());
        }
        Ok(bytes)
    }

    pub(super) fn owner_range(&self, index: u32, reference: String) -> Result<OwnerDecision> {
        match self.kind {
            Format::Workbook => self.range(index, reference).map(Into::into),
            Format::WordTable => {
                let area = viewer::Area::parse(&reference).map_err(|_| denied())?;
                let table = self
                    .tables
                    .iter()
                    .copied()
                    .find(|t| t.index == index && t.fits(area))
                    .ok_or_else(denied)?;
                Ok(OwnerDecision {
                    id: fresh(),
                    grid: Grid::WordTable(table),
                    area,
                    reference,
                })
            }
        }
    }

    pub(super) fn matches(&self, d: &OwnerDecision) -> bool {
        viewer::Area::parse(&d.reference).is_ok_and(|area| area == d.area)
            && match (&d.grid, self.kind) {
                (Grid::Worksheet(sheet), Format::Workbook) => self.sheets.contains(sheet),
                (Grid::WordTable(table), Format::WordTable) => {
                    self.tables.contains(table) && table.fits(d.area)
                }
                _ => false,
            }
    }

    pub(super) fn range(&self, index: u32, reference: String) -> Result<Decision> {
        if self.kind != Format::Workbook {
            return Err(denied());
        }
        let sheet = self
            .sheets
            .iter()
            .find(|s| s.index == index)
            .cloned()
            .ok_or_else(denied)?;
        let area = viewer::Area::parse(&reference).map_err(|_| denied())?;
        Ok(Decision {
            id: fresh(),
            sheet,
            area,
            reference,
        })
    }
}
