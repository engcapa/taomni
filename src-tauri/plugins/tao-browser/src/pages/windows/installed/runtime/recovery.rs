//! Recover only an interrupted, positively identified installation. The SDK
//! owns the sole data lease. Nothing in a record selects a path or a PID.
use super::*;
use serde::{Deserialize, Serialize};
use std::os::windows::io::AsRawHandle;
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ,
    FILE_READ_ATTRIBUTES, FileDispositionInfo, GetFileInformationByHandle,
    SetFileInformationByHandle,
};

mod processes;
#[cfg(test)]
mod tests;

const MARKER: &str = ".cef-owner";
const RECORD: &str = ".taomni-runtime-owner";
const STARTUP: &str = "network-startup";

#[derive(Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Identity {
    volume: u32,
    index: [u32; 2],
    created: [u32; 2],
}

fn key(file: &File) -> io::Result<Identity> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle belongs to file and the output buffer is initialized.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || (info.nFileIndexHigh == 0 && info.nFileIndexLow == 0)
    {
        return Err(failed());
    }
    Ok(Identity {
        volume: info.dwVolumeSerialNumber,
        index: [info.nFileIndexHigh, info.nFileIndexLow],
        created: [
            info.ftCreationTime.dwHighDateTime,
            info.ftCreationTime.dwLowDateTime,
        ],
    })
}

fn directory_key(path: &Path) -> io::Result<Identity> {
    directory(path)?;
    let handle = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    key(&handle)
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Record {
    owner: String,
    generation: String,
    marker: Identity,
    base: Identity,
    launch: Identity,
    container: Identity,
}

pub(super) fn name(owner: Uuid) -> io::Result<String> {
    if owner.get_version_num() != 4 || owner.get_variant() != uuid::Variant::RFC4122 {
        return Err(failed());
    }
    Ok(format!("TaomniCefQA-{}", owner.simple()))
}

pub(super) fn record(
    runtime: &Runtime,
    data: &Path,
    generation: Uuid,
    owner: Uuid,
) -> io::Result<()> {
    directory(data)?;
    let marker = File::open(data.join(MARKER))?;
    let base = runtime.directory.parent().ok_or_else(failed)?;
    if generation.is_nil() || !unique(&marker) || !base.ends_with(name(owner)?) {
        return Err(failed());
    }
    let record = Record {
        owner: owner.to_string(),
        generation: generation.to_string(),
        marker: key(&marker)?,
        base: directory_key(base)?,
        launch: directory_key(runtime.work())?,
        container: directory_key(runtime.sid.folder())?,
    };
    let mut out = File::create_new(base.join(RECORD))?;
    serde_json::to_writer(&mut out, &record).map_err(io::Error::other)?;
    out.sync_all()
}

// Pin the exact file checked below until disposition. A live holder, linked
// file, missing file or path indirection invalidates the entire recovery.
fn exclusive(path: &Path) -> io::Result<File> {
    if path.canonicalize()?.as_os_str() != path.as_os_str() {
        return Err(failed());
    }
    let file = OpenOptions::new()
        .access_mode(FILE_GENERIC_READ | DELETE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .share_mode(0)
        .open(path)?;
    if !file.metadata()?.is_file() || !unique(&file) {
        return Err(failed());
    }
    key(&file)?;
    Ok(file)
}

fn dispose(file: File) -> io::Result<()> {
    let info = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: only a verified, exclusively opened file with DELETE access.
    if unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            (&raw const info).cast(),
            size_of_val(&info) as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

// Windows writes these caches under the process-private launch environment.
// Never use the real ProgramData, TEMP or LocalAppData to find cache files.
fn scratch_file(root: &Path, file: &Path) -> io::Result<File> {
    let name = file
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(failed)?;
    let parent = file.parent().ok_or_else(failed)?;
    let limit = if parent == root.join("temp")
        && name
            .strip_suffix(".tmp")
            .is_some_and(|s| Uuid::parse_str(s).is_ok_and(|id| id.to_string() == s))
    {
        0
    } else if ["drive/ProgramData", "local"]
        .iter()
        .any(|part| parent == root.join(part).join("Microsoft/Windows/Caches"))
        && (name == "cversions.2.db"
            || name
                .strip_suffix(".2.ver0x0000000000000001.db")
                .is_some_and(|s| {
                    Uuid::parse_str(s)
                        .is_ok_and(|id| id.braced().to_string().eq_ignore_ascii_case(s))
                }))
    {
        16 * 1024 * 1024
    } else {
        return Err(failed());
    };
    let held = exclusive(file)?;
    if held.metadata()?.len() > limit {
        return Err(failed());
    }
    Ok(held)
}

fn inspect_tree(root: &Path, mut scratch: Option<&mut Vec<File>>) -> io::Result<Vec<PathBuf>> {
    let mut paths = vec![root.to_owned()];
    let mut next = 0;
    while next < paths.len() {
        let dir = paths[next].clone();
        directory(&dir)?;
        for child in fs::read_dir(dir)? {
            if paths.len() >= 256 || scratch.as_ref().is_some_and(|files| files.len() >= 64) {
                return Err(failed());
            }
            let child = child?;
            if child.file_type()?.is_file() {
                let files = scratch.as_deref_mut().ok_or_else(failed)?;
                files.push(scratch_file(root, &child.path())?);
            } else {
                paths.push(child.path());
            }
        }
        next += 1;
    }
    paths.reverse();
    Ok(paths)
}

fn read_owner(marker: &mut File) -> io::Result<Uuid> {
    let mut bytes = [0; 36];
    if marker.metadata()?.len() != bytes.len() as u64 {
        return Err(failed());
    }
    marker.read_exact(&mut bytes)?;
    let owner = Uuid::try_parse_ascii(&bytes).map_err(|_| failed())?;
    if owner.to_string().as_bytes() != bytes {
        return Err(failed());
    }
    name(owner)?;
    Ok(owner)
}

// Older observers sometimes dropped the runtime after a failed Q receipt
// but retained the writer marker. Absence of the package is not evidence
// of exit. Pin the locked marker, never clear it or re-open this profile.
// If a runtime is still present, full recovery below is the only option.
pub(in crate::pages::windows::installed) fn recover_or_pin(
    data: &Path,
    generation: Uuid,
    index: &Inventory,
) -> io::Result<Option<File>> {
    match recover(data, generation, index) {
        Ok(()) => Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound && !generation.is_nil() => {
            pin_missing(data, &std::env::temp_dir().canonicalize()?).map(Some)
        }
        Err(error) => Err(error),
    }
}

fn pin_missing(data: &Path, temp: &Path) -> io::Result<File> {
    directory(data)?;
    directory(temp)?;
    let mut marker = exclusive(&data.join(MARKER))?;
    marker.try_lock().map_err(|_| failed())?;
    let owner = read_owner(&mut marker)?;
    // symlink_metadata distinguishes a truly absent path from a broken
    // reparse point. An incomplete tree remains subject to the original veto.
    match fs::symlink_metadata(temp.join(name(owner)?)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(marker),
        _ => Err(failed()),
    }
}

pub(in crate::pages::windows::installed) fn recover(
    data: &Path,
    generation: Uuid,
    index: &Inventory,
) -> io::Result<()> {
    directory(data)?;
    let marker_path = data.join(MARKER);
    match fs::symlink_metadata(&marker_path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
        Ok(_) => {}
    }
    let mut marker = exclusive(&marker_path)?;
    marker.try_lock().map_err(|_| failed())?;
    let owner = read_owner(&mut marker)?;
    let base = std::env::temp_dir().canonicalize()?.join(name(owner)?);
    let base_id = directory_key(&base)?;
    let mut proof = exclusive(&base.join(RECORD))?;
    if proof.metadata()?.len() > 1024 {
        return Err(failed());
    }
    let record: Record = serde_json::from_reader(&mut proof).map_err(io::Error::other)?;
    if generation.is_nil()
        || record.generation != generation.to_string()
        || record.owner != owner.to_string()
        || record.marker != key(&marker)?
        || record.base != base_id
    {
        return Err(failed());
    }
    let dir = base.join(format!("g-{}", &index.files[EXECUTABLE].sha256[..12]));
    let startup = base.join(STARTUP);
    let dictionaries = startup.join("Dictionaries");
    let work = base.join("launch");
    directory(&startup)?;
    directory(&dictionaries)?;
    if fs::read_dir(&base)?.count() != 4
        || fs::read_dir(&startup)?.count() != 1
        || fs::read_dir(&dictionaries)?.next().is_some()
        || directory_key(&work)? != record.launch
        || names(&dir)?.iter().ne(index.files.keys())
    {
        return Err(failed());
    }
    let mut locked = Vec::with_capacity(index.files.len());
    let launch_dirs = inspect_tree(&work, Some(&mut locked))?;
    let image = dir.join(EXECUTABLE);
    processes::require_absent(&image)?;
    for (name, expected) in &index.files {
        let mut file = exclusive(&dir.join(name))?;
        if file.metadata()?.len() != expected.bytes || digest(&mut file)? != expected.sha256 {
            return Err(failed());
        }
        locked.push(file);
    }
    security::retire_interrupted(&image, |folder| {
        if directory_key(folder)? != record.container {
            return Err(failed());
        }
        inspect_tree(folder, None)?;
        Ok(())
    })?;
    for file in locked {
        dispose(file)?;
    }
    for path in launch_dirs
        .into_iter()
        .chain([dictionaries, startup, dir.join("locales"), dir])
    {
        fs::remove_dir(path)?;
    }
    dispose(proof)?;
    fs::remove_dir(&base)?;
    // Keep the profile quarantined if any cleanup above was incomplete.
    dispose(marker)?;
    crate::pages::temporary::retire_interrupted(data, generation)
}
