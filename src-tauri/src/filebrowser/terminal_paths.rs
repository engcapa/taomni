//! Best-effort hints for a user-requested terminal snapshot. Never follow
//! links or query remote volumes. A later explicit open always stats again.
use std::path::{Component, Path, PathBuf};

#[tauri::command]
pub async fn terminal_local_path_kinds(paths: Vec<String>) -> Vec<Option<&'static str>> {
    tauri::async_runtime::spawn_blocking(move || {
        let allowed = local_volumes();
        paths
            .iter()
            .take(128)
            .map(|raw| {
                let path = Path::new(raw);
                if raw.len() > 4096 || !path.is_absolute() || !allowed(path) {
                    return None;
                }
                classify(path)
            })
            .collect::<Vec<_>>()
    })
    .await
    .unwrap_or_default()
}

fn classify(path: &Path) -> Option<&'static str> {
    let mut prefix = PathBuf::new();
    let mut kind = "directory";
    for (index, part) in path.components().enumerate() {
        if index > 64 || part == Component::ParentDir {
            return None;
        }
        prefix.push(part);
        let Component::Normal(_) = part else { continue };
        let meta = std::fs::symlink_metadata(&prefix).ok()?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & winapi::um::winnt::FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return None;
            }
        }
        kind = if meta.is_dir() {
            "directory"
        } else if meta.is_file() {
            "file"
        } else {
            return None;
        };
    }
    Some(kind)
}

#[cfg(windows)]
fn local_volumes() -> impl Fn(&Path) -> bool {
    use std::path::Prefix;
    use winapi::um::fileapi::QueryDosDeviceW;
    |path: &Path| {
        let Some(Component::Prefix(prefix)) = path.components().next() else {
            return false;
        };
        let Prefix::Disk(letter) = prefix.kind() else {
            return false;
        };
        // Query the DOS device mapping only. GetDriveType or a metadata call
        // on a redirected drive could contact the server.
        let drive = [letter as u16, b':' as u16, 0];
        let mut buffer = [0u16; 512];
        // SAFETY: null-terminated drive name, writable buffer in UTF-16 units.
        let len =
            unsafe { QueryDosDeviceW(drive.as_ptr(), buffer.as_mut_ptr(), buffer.len() as u32) };
        let target = String::from_utf16_lossy(&buffer[..len as usize]);
        let device = target.split('\0').next().unwrap_or_default();
        device
            .strip_prefix(r"\Device\HarddiskVolume")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    }
}

#[cfg(unix)]
fn local_volumes() -> impl Fn(&Path) -> bool {
    let mounts = local_mounts().unwrap_or_default();
    move |path: &Path| {
        // Do not enter automounts, even to reach a local submount.
        mounts
            .iter()
            .any(|(root, local)| *local && root == Path::new("/"))
            && !mounts
                .iter()
                .any(|(root, local)| !local && path.starts_with(root))
    }
}

#[cfg(target_os = "linux")]
fn local_mounts() -> Option<Vec<(PathBuf, bool)>> {
    std::fs::read_to_string("/proc/self/mounts")
        .ok()?
        .lines()
        .map(|line| {
            let mut fields = line.split_whitespace();
            let mount = fields
                .nth(1)?
                .replace(r"\040", " ")
                .replace(r"\011", "\t")
                .replace(r"\012", "\n")
                .replace(r"\134", "\\");
            let local = matches!(
                fields.next()?,
                "ext2"
                    | "ext3"
                    | "ext4"
                    | "btrfs"
                    | "xfs"
                    | "zfs"
                    | "tmpfs"
                    | "ramfs"
                    | "overlay"
                    | "f2fs"
            );
            Some((PathBuf::from(mount), local))
        })
        .collect()
}

#[cfg(target_os = "macos")]
fn local_mounts() -> Option<Vec<(PathBuf, bool)>> {
    use std::os::unix::ffi::OsStringExt;
    // MNT_NOWAIT reads the cached mount list without refreshing network stats.
    let mut entries = Vec::<libc::statfs>::with_capacity(1024);
    let bytes = entries.capacity() * size_of::<libc::statfs>();
    // SAFETY: getfsstat writes at most the supplied buffer size and returns
    // the number of initialized records. Reject a possibly truncated list.
    unsafe {
        let count = libc::getfsstat(entries.as_mut_ptr(), bytes as i32, libc::MNT_NOWAIT);
        if count <= 0 || count as usize >= entries.capacity() {
            return None;
        }
        entries.set_len(count as usize);
    }
    Some(
        entries
            .iter()
            .map(|entry| {
                let bytes = entry
                    .f_mntonname
                    .iter()
                    .take_while(|&&b| b != 0)
                    .map(|&b| b as u8)
                    .collect();
                (
                    PathBuf::from(std::ffi::OsString::from_vec(bytes)),
                    entry.f_flags & libc::MNT_LOCAL as u32 != 0,
                )
            })
            .collect(),
    )
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
fn local_mounts() -> Option<Vec<(PathBuf, bool)>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_is_irrelevant() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("report.txt");
        std::fs::create_dir(&folder).unwrap();
        let file = folder.join("plain");
        std::fs::write(&file, []).unwrap();
        assert_eq!(classify(&folder.canonicalize().unwrap()), Some("directory"));
        assert_eq!(classify(&file.canonicalize().unwrap()), Some("file"));
        assert_eq!(classify(&folder.join("missing")), None);
    }

    #[cfg(windows)]
    #[test]
    fn rejects_unc_and_device_names() {
        let allowed = local_volumes();
        for path in [r"\\host\share\foo", r"\\?\C:\foo", r"\\.\COM1"] {
            assert!(!allowed(Path::new(path)));
        }
    }
}
