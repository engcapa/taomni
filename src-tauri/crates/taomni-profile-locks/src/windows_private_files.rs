//! Private local routing/proof files. Open one verified directory, then use
//! handle-relative child operations; never follow a leaf reparse point or
//! chmod/overwrite an object with unverified ownership or a second link.
//! The profile's actual owner and writable trustees are checked, not inferred
//! from a path under APPDATA. This protects against other normal OS users,
//! not the trusted SID itself, SYSTEM or a machine administrator.
#[path = "windows_private_sqlite.rs"]
mod sqlite;
pub use sqlite::pending_agent_restore;
pub use sqlite::{
    JournalMember, JournalReview, LeaseBatch, LeaseReview, PreviousCopies, PreviousCopy,
    PrivateSqlite, PrivateSqliteDirectory, PrivateWriter, ReplacementProgress, RestoreParent,
    RestoreParents, RotationProgress, SafetyCopyReview, StagedArchiveReview,
    create_sqlite_directory, inspect_previous_agents, inspect_restore_parents,
    list_previous_agents_offline, list_restore_parents_offline, remove_worker_lease_if,
    review_closed_agent_member, review_committed_agent_member, review_next_worker_lease_batch,
    review_orchestration_acl, review_previous_agent_acl, review_profile_acl,
    review_published_agent_member, review_replaced_agent_member, review_restore_parent_acl,
    review_rotating_agent_member, review_safety_copy_acl, review_staged_archive_acl,
    review_uncommitted_agent_member, review_worker_lease_acl, staged_archive_needs_review,
    write_worker_lease,
};

use crate::windows_identity::LogonIdentity;
use std::{
    ffi::{OsStr, OsString, c_void},
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    mem::{offset_of, size_of},
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::OpenOptionsExt,
        io::{AsHandle, AsRawHandle, FromRawHandle, RawHandle},
    },
    path::{Path, PathBuf},
    ptr::null_mut,
    sync::atomic::{AtomicU64, Ordering},
};

const READ: u32 = 0x0012_0089; // FILE_GENERIC_READ
const WRITE: u32 = 0x0012_0116; // FILE_GENERIC_WRITE
const DELETE: u32 = 0x0001_0000;
const SHARE_READ: u32 = 1;
const SHARE_WRITE: u32 = 2;
const SHARE_DELETE: u32 = 4;
const OPEN: u32 = 1; // FILE_OPEN (NtCreateFile disposition)
const CREATE: u32 = 2; // FILE_CREATE, never overwrite a named object
const DIRECTORY_ATTRIBUTE: u32 = 0x10;
const REPARSE_ATTRIBUTE: u32 = 0x400;
const DIRECTORY_HANDLE_FLAGS: u32 = 0x0200_0000 | 0x0020_0000;
const OBJ_CASE_INSENSITIVE: u32 = 0x40;
const OBJ_DONT_REPARSE: u32 = 0x1000;
const FILE_SYNCHRONOUS_IO_NONALERT: u32 = 0x20;
const FILE_NON_DIRECTORY_FILE: u32 = 0x40;
const FILE_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_RENAME_INFORMATION: i32 = 10;
const FILE_DISPOSITION_INFORMATION: i32 = 13;
const FILE_TYPE_DISK: u32 = 1;
const MAX_PRIVATE_BYTES: usize = 1024 * 1024;

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *mut u16,
}
#[repr(C)]
struct ObjectAttributes {
    length: u32,
    root_directory: RawHandle,
    object_name: *mut UnicodeString,
    attributes: u32,
    security_descriptor: *mut c_void,
    security_quality_of_service: *mut c_void,
}
#[repr(C)]
struct IoStatusBlock {
    status_or_pointer: usize,
    information: usize,
}
#[repr(C)]
struct RenameInformation {
    replace_if_exists: u8,
    root_directory: RawHandle,
    file_name_length: u32,
    file_name: [u16; 1],
}
#[repr(C)]
struct FileInformation {
    attributes: u32,
    creation_time: [u32; 2],
    last_access_time: [u32; 2],
    last_write_time: [u32; 2],
    volume_serial_number: u32,
    file_size_high: u32,
    file_size_low: u32,
    number_of_links: u32,
    index_high: u32,
    index_low: u32,
}
#[repr(C)]
struct SecurityAttributes {
    length: u32,
    descriptor: *mut c_void,
    inherit_handle: i32,
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtCreateFile(
        handle: *mut RawHandle,
        desired_access: u32,
        object_attributes: *mut ObjectAttributes,
        io_status: *mut IoStatusBlock,
        allocation_size: *mut i64,
        file_attributes: u32,
        share_access: u32,
        create_disposition: u32,
        create_options: u32,
        ea_buffer: *mut c_void,
        ea_length: u32,
    ) -> i32;
    fn NtSetInformationFile(
        handle: RawHandle,
        io_status: *mut IoStatusBlock,
        file_information: *mut c_void,
        length: u32,
        information_class: i32,
    ) -> i32;
    fn RtlNtStatusToDosError(status: i32) -> u32;
}
#[link(name = "advapi32")]
unsafe extern "system" {
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        sddl: *const u16,
        revision: u32,
        descriptor: *mut *mut c_void,
        size: *mut u32,
    ) -> i32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn LocalFree(memory: *mut c_void) -> *mut c_void;
    fn CreateDirectoryW(path: *const u16, attributes: *mut SecurityAttributes) -> i32;
    fn GetFileType(handle: RawHandle) -> u32;
    fn GetFileInformationByHandle(handle: RawHandle, information: *mut FileInformation) -> i32;
    fn GetFinalPathNameByHandleW(handle: RawHandle, path: *mut u16, len: u32, flags: u32) -> u32;
    fn GetDriveTypeW(path: *const u16) -> u32;
    fn GetVolumeInformationByHandleW(
        handle: RawHandle,
        volume: *mut u16,
        volume_len: u32,
        serial: *mut u32,
        component_len: *mut u32,
        flags: *mut u32,
        filesystem: *mut u16,
        filesystem_len: u32,
    ) -> i32;
}

fn unsafe_object() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "unverified local profile/file owner, ACL or identity",
    )
}
fn nt_result(status: i32) -> io::Result<()> {
    if status < 0 {
        Err(io::Error::from_raw_os_error(
            unsafe { RtlNtStatusToDosError(status) } as i32,
        ))
    } else if status == 0 {
        Ok(())
    } else {
        // Synchronous opened handles; never consume a pending/incomplete result.
        Err(unsafe_object())
    }
}
fn wide_null(text: &OsStr) -> io::Result<Vec<u16>> {
    let mut wide: Vec<u16> = text.encode_wide().collect();
    if wide.contains(&0) {
        return Err(unsafe_object());
    }
    wide.push(0);
    Ok(wide)
}
struct Descriptor(*mut c_void);
impl Descriptor {
    fn from_sddl(sddl: &str) -> io::Result<Self> {
        let text = wide_null(OsStr::new(sddl))?;
        let mut descriptor = null_mut();
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(),
                1,
                &mut descriptor,
                null_mut(),
            )
        } == 0
            || descriptor.is_null()
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(descriptor))
    }
}
impl Drop for Descriptor {
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0);
        }
    }
}

/// Both handles must still identify the same single-link, non-reparse disk file.
pub(crate) fn same_lock_file(original: &File, current: &File) -> bool {
    let (Ok(a), Ok(b)) = (file_info(original, false), file_info(current, false)) else {
        return false;
    };
    let id = |info: FileInformation| (info.volume_serial_number, info.index_high, info.index_low);
    a.volume_serial_number != 0 && (a.index_low != 0 || a.index_high != 0) && id(a) == id(b)
}

fn file_info(file: &File, directory: bool) -> io::Result<FileInformation> {
    if unsafe { GetFileType(file.as_raw_handle()) } != FILE_TYPE_DISK {
        return Err(unsafe_object());
    }
    let mut info = std::mem::MaybeUninit::<FileInformation>::uninit();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let info = unsafe { info.assume_init() };
    if info.attributes & REPARSE_ATTRIBUTE != 0
        || (info.attributes & DIRECTORY_ATTRIBUTE != 0) != directory
        || (!directory && info.number_of_links != 1)
    {
        return Err(unsafe_object());
    }
    Ok(info)
}

fn local_drive(root: &File) -> io::Result<PathBuf> {
    // Query the opened directory (not caller path). UNC/device/mapped remote
    // volumes are not an eligible local profile. NTFS/removable local drives
    // must independently prove persistent owner/DACL below.
    let mut name = vec![0u16; 32768];
    let len = unsafe {
        GetFinalPathNameByHandleW(
            root.as_raw_handle(),
            name.as_mut_ptr(),
            name.len() as u32,
            0,
        )
    } as usize;
    let text = name.get(..len).ok_or_else(unsafe_object)?;
    let prefix: Vec<u16> = r"\\?\".encode_utf16().collect();
    if text.len() < 7
        || !text.starts_with(&prefix)
        || !((b'A' as u16..=b'Z' as u16).contains(&text[4])
            || (b'a' as u16..=b'z' as u16).contains(&text[4]))
        || text[5] != b':' as u16
        || text[6] != b'\\' as u16
    {
        return Err(unsafe_object());
    }
    let drive = [text[4], b':' as u16, b'\\' as u16, 0];
    if !matches!(unsafe { GetDriveTypeW(drive.as_ptr()) }, 2 | 3 | 6) {
        return Err(unsafe_object());
    }
    let mut flags = 0;
    if unsafe {
        GetVolumeInformationByHandleW(
            root.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            &mut flags,
            null_mut(),
            0,
        )
    } == 0
        || flags & 0x8 == 0
    {
        // FILE_PERSISTENT_ACLS
        return Err(unsafe_object());
    }
    Ok(PathBuf::from(OsString::from_wide(text)))
}

/// Create an entirely new private directory, never repair an existing ACL.
/// The caller chooses an owned, local parent (e.g. a disposable fixture).
/// No contents may be written before opening and verifying the new root.
pub fn create_private_directory(path: &Path) -> io::Result<()> {
    let identity = LogonIdentity::current()?;
    create_directory_with_descriptor(path, &identity.private_file_sddl())?;
    verify_private_directory(path)
}

/// Reject inherited or shared access before listing an existing private directory.
pub fn verify_private_directory(path: &Path) -> io::Result<()> {
    let root = ProfileDirectory::open(path, false)?;
    if !root
        .identity
        .verify_private_file_dacl(root.handle.as_handle())
    {
        return Err(unsafe_object());
    }
    Ok(())
}
fn create_directory_with_descriptor(path: &Path, sddl: &str) -> io::Result<()> {
    let descriptor = Descriptor::from_sddl(sddl)?;
    let wide = wide_null(path.as_os_str())?;
    let mut attributes = SecurityAttributes {
        length: size_of::<SecurityAttributes>() as u32,
        descriptor: descriptor.0,
        inherit_handle: 0,
    };
    if unsafe { CreateDirectoryW(wide.as_ptr(), &mut attributes) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

struct ProfileDirectory {
    handle: File,
    identity: LogonIdentity,
    protected: bool,
    // Keep the verified inheritance proof's directory objects opened through
    // the entire child operation without sharing DELETE on these objects.
    _inheritance: Vec<File>,
}
fn open_directory(path: &Path, write: bool) -> io::Result<File> {
    let handle = OpenOptions::new()
        .access_mode(READ | 0x20 | if write { 2 } else { 0 })
        .share_mode(SHARE_READ | SHARE_WRITE)
        .custom_flags(DIRECTORY_HANDLE_FLAGS)
        .open(path)?;
    file_info(&handle, true)?;
    Ok(handle)
}
impl ProfileDirectory {
    fn open(path: &Path, write: bool) -> io::Result<Self> {
        let identity = LogonIdentity::current()?;
        // Hold a directory handle without sharing DELETE. All subsequent
        // children are opened relative to this exact object, not a re-read
        // profile pathname. Do not follow a reparse point at the root.
        let handle = open_directory(path, write)?;
        let final_path = local_drive(&handle)?;
        let protected = identity
            .verified_profile_acl(handle.as_handle())
            .ok_or_else(unsafe_object)?;
        let mut ancestry = Vec::new();
        if !protected {
            for ancestor in final_path.ancestors().skip(1) {
                let parent = open_directory(ancestor, false)?;
                let parent_protected = identity
                    .verified_ancestor_acl(parent.as_handle())
                    .ok_or_else(unsafe_object)?;
                ancestry.push(parent);
                if parent_protected {
                    break;
                }
            }
        }
        let result = Self {
            handle,
            identity,
            protected,
            _inheritance: ancestry,
        };
        result.verify_root()?;
        Ok(result)
    }

    fn verify_root(&self) -> io::Result<()> {
        // Detect a newly unprotected root when the original proof did not
        // include its ancestor chain; there is no unsafe retry/fallback.
        if self.identity.verified_profile_acl(self.handle.as_handle()) != Some(self.protected) {
            return Err(unsafe_object());
        }
        Ok(())
    }

    fn open_child(
        &self,
        name: &str,
        access: u32,
        share: u32,
        disposition: u32,
        descriptor: Option<&Descriptor>,
    ) -> io::Result<File> {
        self.verify_root()?;
        validate_name(name)?;
        let mut wide: Vec<u16> = name.encode_utf16().collect();
        let length = (wide.len() * 2) as u16;
        let mut unicode = UnicodeString {
            length,
            maximum_length: length,
            buffer: wide.as_mut_ptr(),
        };
        let mut attrs = ObjectAttributes {
            length: size_of::<ObjectAttributes>() as u32,
            root_directory: self.handle.as_raw_handle(),
            object_name: &mut unicode,
            attributes: OBJ_CASE_INSENSITIVE | OBJ_DONT_REPARSE,
            security_descriptor: descriptor.map_or(null_mut(), |sd| sd.0),
            security_quality_of_service: null_mut(),
        };
        let mut status = IoStatusBlock {
            status_or_pointer: 0,
            information: 0,
        };
        let mut handle = null_mut();
        let result = unsafe {
            NtCreateFile(
                &mut handle,
                access,
                &mut attrs,
                &mut status,
                null_mut(),
                0x80,
                share,
                disposition,
                FILE_SYNCHRONOUS_IO_NONALERT | FILE_NON_DIRECTORY_FILE | FILE_OPEN_REPARSE_POINT,
                null_mut(),
                0,
            )
        };
        nt_result(result)?;
        if handle.is_null() {
            return Err(unsafe_object());
        }
        Ok(unsafe { File::from_raw_handle(handle) })
    }
    fn verify_private(&self, file: &File, max: usize) -> io::Result<()> {
        let metadata = file_info(file, false)?;
        let size = (metadata.file_size_high as u64) << 32 | metadata.file_size_low as u64;
        if size > max as u64 || !self.identity.verify_private_file_dacl(file.as_handle()) {
            return Err(unsafe_object());
        }
        Ok(())
    }
    fn verify_replaceable(&self, file: &File) -> io::Result<()> {
        // Migration from old inherited records is safe only when the actual
        // ordinary file is singly linked and untrusted trustees cannot write
        // or delete it. An unsafe legacy file is preserved, not repaired.
        file_info(file, false)?;
        if !self.identity.verify_trusted_container_acl(file.as_handle()) {
            return Err(unsafe_object());
        }
        Ok(())
    }
}
fn validate_name(name: &str) -> io::Result<()> {
    let first = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    if name.is_empty()
        || name.len() > 160
        || name.ends_with('.')
        || name == "."
        || name == ".."
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        || matches!(first.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (first.len() == 4
            && (first.starts_with("COM") || first.starts_with("LPT"))
            && first.as_bytes()[3].is_ascii_digit())
    {
        return Err(unsafe_object());
    }
    Ok(())
}
fn parts(path: &Path) -> io::Result<(&Path, &str)> {
    let name = path
        .file_name()
        .and_then(OsStr::to_str)
        .ok_or_else(unsafe_object)?;
    validate_name(name)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(unsafe_object)?;
    Ok((parent, name))
}
fn bounded_read(file: &mut File, max: usize) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    file.take(max as u64 + 1).read_to_end(&mut data)?;
    if data.len() > max {
        return Err(unsafe_object());
    }
    Ok(data)
}

/// Read an exact owner-only file from a verified local root. Share read and
/// DELETE for atomic publisher replacement, but not writes during the read.
pub fn read_private(path: &Path, max: usize) -> io::Result<Vec<u8>> {
    if max > MAX_PRIVATE_BYTES {
        return Err(unsafe_object());
    }
    let (parent, name) = parts(path)?;
    let root = ProfileDirectory::open(parent, false)?;
    let mut file = root.open_child(name, READ, SHARE_READ | SHARE_DELETE, OPEN, None)?;
    root.verify_private(&file, max)?;
    root.verify_root()?;
    bounded_read(&mut file, max)
}

fn set_disposition(file: &File) -> io::Result<()> {
    let mut delete = 1u8;
    let mut status = IoStatusBlock {
        status_or_pointer: 0,
        information: 0,
    };
    nt_result(unsafe {
        NtSetInformationFile(
            file.as_raw_handle(),
            &mut status,
            (&mut delete as *mut u8).cast(),
            1,
            FILE_DISPOSITION_INFORMATION,
        )
    })
}
struct PendingFile {
    file: File,
    published: bool,
}
impl Drop for PendingFile {
    fn drop(&mut self) {
        if !self.published {
            let _ = set_disposition(&self.file);
        }
    }
}

fn rename_child(file: &File, root: &ProfileDirectory, name: &str, replace: bool) -> io::Result<()> {
    let wide: Vec<u16> = name.encode_utf16().collect();
    let offset = offset_of!(RenameInformation, file_name);
    let len = (offset + wide.len() * 2).max(size_of::<RenameInformation>());
    let mut storage = vec![0usize; len.div_ceil(size_of::<usize>())];
    let info = storage.as_mut_ptr().cast::<RenameInformation>();
    unsafe {
        (*info).replace_if_exists = u8::from(replace);
        (*info).root_directory = root.handle.as_raw_handle();
        (*info).file_name_length = (wide.len() * 2) as u32;
        std::ptr::copy_nonoverlapping(
            wide.as_ptr(),
            std::ptr::addr_of_mut!((*info).file_name).cast::<u16>(),
            wide.len(),
        );
    }
    let mut status = IoStatusBlock {
        status_or_pointer: 0,
        information: 0,
    };
    nt_result(unsafe {
        NtSetInformationFile(
            file.as_raw_handle(),
            &mut status,
            info.cast(),
            len as u32,
            FILE_RENAME_INFORMATION,
        )
    })
}

/// Write an owner-only file with its protected DACL from the moment of
/// creation. Publish atomically using the same verified directory handle.
/// Existing records are replaced only if safe; no direct-write fallback.
pub fn write_private_atomic(path: &Path, data: &[u8], replace: bool) -> io::Result<()> {
    if data.len() > MAX_PRIVATE_BYTES {
        return Err(unsafe_object());
    }
    let (parent, name) = parts(path)?;
    let root = ProfileDirectory::open(parent, true)?;
    let replacing = match root.open_child(name, READ, SHARE_READ | SHARE_DELETE, OPEN, None) {
        Ok(existing) if replace => {
            root.verify_replaceable(&existing)?;
            true
        }
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "private file already exists",
            ));
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(e),
    };
    let descriptor = Descriptor::from_sddl(&root.identity.private_file_sddl())?;
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| unsafe_object())?;
    let temporary = format!(
        ".taomni-private-{}-{}-{}.tmp",
        std::process::id(),
        time.as_nanos(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    );
    let file = root.open_child(
        &temporary,
        READ | WRITE | DELETE,
        SHARE_READ | SHARE_DELETE,
        CREATE,
        Some(&descriptor),
    )?;
    let mut pending = PendingFile {
        file,
        published: false,
    };
    root.verify_private(&pending.file, data.len())?;
    pending.file.write_all(data)?;
    pending.file.sync_all()?;
    root.verify_private(&pending.file, data.len())?;
    root.verify_root()?;
    rename_child(&pending.file, &root, name, replacing)?;
    pending.published = true;
    Ok(())
}

/// Delete only the exact verified file object that matched the caller's
/// ownership predicate. A changed/untrusted/linked record is never removed.
pub fn remove_private_if(
    path: &Path,
    max: usize,
    matches: impl FnOnce(&[u8]) -> bool,
) -> io::Result<bool> {
    if max > MAX_PRIVATE_BYTES {
        return Err(unsafe_object());
    }
    let (parent, name) = parts(path)?;
    let root = ProfileDirectory::open(parent, false)?;
    let mut file = match root.open_child(name, READ | DELETE, SHARE_READ, OPEN, None) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    root.verify_private(&file, max)?;
    if !matches(&bounded_read(&mut file, max)?) {
        return Ok(false);
    }
    root.verify_root()?;
    set_disposition(&file)?;
    Ok(true)
}

#[cfg(test)]
#[path = "windows_private_files_tests.rs"]
mod tests;
