//! Local named-pipe peer identity from OS tokens, never caller assertions.
//! This is not isolation from the same logon user.
use std::{
    ffi::c_void,
    io,
    mem::{MaybeUninit, size_of},
    os::windows::io::{AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle, RawHandle},
    ptr::null_mut,
};

#[path = "windows_staging_identity.rs"]
mod staging_identity;

const TOKEN_QUERY: u32 = 8;
const TOKEN_USER: i32 = 1;
const TOKEN_STATISTICS: i32 = 10;
const TOKEN_SESSION: i32 = 12;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const SYNCHRONIZE: u32 = 0x0010_0000;
const WAIT_TIMEOUT: u32 = 258;
const SE_FILE_OBJECT: i32 = 1;
const OWNER_SECURITY_INFORMATION: u32 = 1;
const DACL_SECURITY_INFORMATION: u32 = 4;
const SE_DACL_PROTECTED: u16 = 0x1000;
const FILE_GENERIC_READ_WRITE: u32 = 0x0012_019f;
const GENERIC_READ_WRITE: u32 = 0xc000_0000;
/// OpenOptionsExt::security_qos_flags adds SECURITY_SQOS_PRESENT itself.
pub const PIPE_SECURITY_IDENTIFICATION: u32 = 0x0001_0000;

#[repr(C)]
struct TokenUser {
    sid: *mut c_void,
    attributes: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
struct Luid {
    low: u32,
    high: i32,
}
#[repr(C)]
struct TokenStatistics {
    id: Luid,
    authentication_id: Luid,
    expiration_time: i64,
    token_type: i32,
    impersonation_level: i32,
    dynamic_charged: u32,
    dynamic_available: u32,
    group_count: u32,
    privilege_count: u32,
    modified_id: Luid,
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(process: RawHandle, access: u32, token: *mut RawHandle) -> i32;
    fn OpenThreadToken(
        thread: RawHandle,
        access: u32,
        open_as_self: i32,
        token: *mut RawHandle,
    ) -> i32;
    fn GetTokenInformation(
        token: RawHandle,
        class: i32,
        data: *mut c_void,
        length: u32,
        written: *mut u32,
    ) -> i32;
    fn IsValidSid(sid: *mut c_void) -> i32;
    fn GetLengthSid(sid: *mut c_void) -> u32;
    fn ConvertSidToStringSidW(sid: *mut c_void, string_sid: *mut *mut u16) -> i32;
    fn ImpersonateNamedPipeClient(pipe: RawHandle) -> i32;
    fn RevertToSelf() -> i32;
    fn GetSecurityInfo(
        handle: RawHandle,
        object_type: i32,
        information: u32,
        owner: *mut *mut c_void,
        group: *mut *mut c_void,
        dacl: *mut *mut c_void,
        sacl: *mut *mut c_void,
        descriptor: *mut *mut c_void,
    ) -> u32;
    fn GetSecurityDescriptorControl(
        descriptor: *mut c_void,
        control: *mut u16,
        revision: *mut u32,
    ) -> i32;
    fn GetAce(acl: *mut c_void, index: u32, ace: *mut *mut c_void) -> i32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> RawHandle;
    fn GetCurrentThread() -> RawHandle;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> RawHandle;
    fn WaitForSingleObject(handle: RawHandle, milliseconds: u32) -> u32;
    fn GetNamedPipeClientProcessId(pipe: RawHandle, pid: *mut u32) -> i32;
    fn GetNamedPipeServerProcessId(pipe: RawHandle, pid: *mut u32) -> i32;
    fn GetNamedPipeClientSessionId(pipe: RawHandle, session: *mut u32) -> i32;
    fn GetNamedPipeServerSessionId(pipe: RawHandle, session: *mut u32) -> i32;
    fn LocalFree(memory: *mut c_void) -> *mut c_void;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogonIdentity {
    sid: String,
    session: u32,
    authentication_id: Luid,
}
impl LogonIdentity {
    pub fn current() -> io::Result<Self> {
        process_identity(unsafe { GetCurrentProcess() })
    }
    /// Explicit owner and protected, non-inheriting exact token SID DACL.
    /// Pipe creation additionally enforces one instance and local-only.
    pub fn pipe_sddl(&self) -> String {
        format!("O:{}D:P(A;;GRGW;;;{})", self.sid, self.sid)
    }
    /// Inspect the security descriptor on the connected/open pipe handle,
    /// not the path or a caller's SDDL. No extra ACE or unprotected DACL.
    pub fn verify_pipe_dacl(&self, pipe: BorrowedHandle<'_>) -> bool {
        self.exact_dacl(pipe, &[FILE_GENERIC_READ_WRITE, GENERIC_READ_WRITE])
    }

    pub(super) fn sqlite_directory_sddl(&self) -> String {
        format!("O:{}D:P(A;OICI;FA;;;{})", self.sid, self.sid)
    }

    /// SQLite creates journals with inherited ACLs. A trusted writer-only
    /// directory is insufficient if other SIDs can read its future files.
    pub(super) fn verify_sqlite_acl(&self, handle: BorrowedHandle<'_>, directory: bool) -> bool {
        actual_acl(handle).is_ok_and(|acl| {
            acl.owner == self.sid
                && acl.entries.iter().all(|ace| {
                    ace.kind == 1
                        || (ace.kind == 0
                            && (self.trusted_host_sid(&ace.sid)
                                || (directory && ace.flags & 8 != 0 && ace.sid == "S-1-3-0")))
                })
                && (!directory
                    || acl.entries.iter().any(|ace| {
                        ace.kind == 0
                            && ace.flags & 1 != 0
                            && ace.sid == self.sid
                            && (ace.mask & 0x001f_01ff == 0x001f_01ff
                                || ace.mask & 0x1000_0000 != 0)
                    }))
        })
    }

    // Only tighten ordinary read-sharing on an owner-controlled legacy file.
    // Replacing deny ACEs could grant rights the owner did not previously have.
    pub(super) fn legacy_read_acl(&self, file: BorrowedHandle<'_>) -> io::Result<Vec<u8>> {
        self.migration_acl(file, false)
    }

    pub(super) fn legacy_directory_acl(&self, dir: BorrowedHandle<'_>) -> io::Result<Vec<u8>> {
        self.migration_acl(dir, true)
    }

    fn migration_acl(&self, file: BorrowedHandle<'_>, directory: bool) -> io::Result<Vec<u8>> {
        let acl = actual_acl(file)?;
        // A legacy directory may grant inheritable read/traverse. Do not
        // discard denies or broaden an inherit-only or partial owner grant.
        const INHERITED: u8 = 0x10;
        const OBJECT_AND_CONTAINER: u8 = 0x03;
        let allowed = if directory {
            INHERITED | OBJECT_AND_CONTAINER
        } else {
            INHERITED
        };
        if !self.trusted_container_acl(&acl)
            || acl
                .entries
                .iter()
                .any(|ace| ace.kind != 0 || ace.flags & !allowed != 0)
            || !acl
                .entries
                .iter()
                .any(|ace| ace.sid == self.sid && matches!(ace.mask, 0x001f_01ff | 0x1000_0000))
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut bytes = acl.owner.into_bytes();
        bytes.push(u8::from(acl.protected));
        for ace in acl.entries {
            bytes.push(ace.flags);
            bytes.extend_from_slice(&ace.mask.to_le_bytes());
            bytes.extend_from_slice(ace.sid.as_bytes());
            bytes.push(0);
        }
        Ok(bytes)
    }

    // Bind an offline review to the same interactive logon, including
    // unchanged guards and their actual ACLs. These bytes stay local.
    pub(super) fn safety_evidence(&self, handle: BorrowedHandle<'_>) -> io::Result<Vec<u8>> {
        let acl = actual_acl(handle)?;
        if !self.trusted_container_acl(&acl) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut out = Vec::new();
        out.extend_from_slice(&self.session.to_le_bytes());
        out.extend_from_slice(&self.authentication_id.low.to_le_bytes());
        out.extend_from_slice(&self.authentication_id.high.to_le_bytes());
        out.extend_from_slice(self.sid.as_bytes());
        out.push(0);
        out.push(u8::from(acl.protected));
        for entry in acl.entries {
            out.extend([entry.kind, entry.flags]);
            out.extend_from_slice(&entry.mask.to_le_bytes());
            out.extend_from_slice(entry.sid.as_bytes());
            out.push(0);
        }
        Ok(out)
    }

    pub(super) fn exact_sqlite_directory(&self, dir: BorrowedHandle<'_>) -> bool {
        actual_acl(dir).is_ok_and(|acl| {
            acl.owner == self.sid
                && acl.protected
                && acl.entries.len() == 1
                && acl.entries[0].kind == 0
                && acl.entries[0].flags == 3
                && matches!(acl.entries[0].mask, 0x001f_01ff | 0x1000_0000)
                && acl.entries[0].sid == self.sid
        })
    }

    pub(super) fn private_file_sddl(&self) -> String {
        format!("O:{}D:P(A;;FA;;;{})", self.sid, self.sid)
    }

    pub(super) fn verify_private_file_dacl(&self, file: BorrowedHandle<'_>) -> bool {
        // FILE_ALL_ACCESS or its equivalent GENERIC_ALL representation.
        self.exact_dacl(file, &[0x001f_01ff, 0x1000_0000])
    }

    fn exact_dacl(&self, handle: BorrowedHandle<'_>, masks: &[u32]) -> bool {
        actual_acl(handle).is_ok_and(|acl| {
            acl.owner == self.sid
                && acl.protected
                && acl.entries.len() == 1
                && acl.entries[0].kind == 0
                && acl.entries[0].flags == 0
                && masks.contains(&acl.entries[0].mask)
                && acl.entries[0].sid == self.sid
        })
    }

    /// A profile directory may retain its existing inherited permissions; do
    /// not lower its existing ACL just to publish discovery. The actual
    /// owner must be this SID and no untrusted trustee may mutate the object.
    /// SYSTEM and local Administrators are part of the host trust boundary.
    pub(super) fn verify_trusted_container_acl(&self, handle: BorrowedHandle<'_>) -> bool {
        self.verified_profile_acl(handle).is_some()
    }

    /// The boolean is the actual DACL's protection bit. An unprotected root
    /// also needs proof of the trusted inheritance chain up to a protected
    /// ancestor (or the volume root) before it can be used.
    pub(super) fn verified_profile_acl(&self, handle: BorrowedHandle<'_>) -> Option<bool> {
        actual_acl(handle)
            .ok()
            .filter(|acl| self.trusted_container_acl(acl))
            .map(|acl| acl.protected)
    }

    pub(super) fn verified_ancestor_acl(&self, handle: BorrowedHandle<'_>) -> Option<bool> {
        actual_acl(handle)
            .ok()
            .filter(|acl| self.trusted_ancestor_acl(acl))
            .map(|acl| acl.protected)
    }

    fn trusted_host_sid(&self, sid: &str) -> bool {
        sid == self.sid || sid == "S-1-5-18" || sid == "S-1-5-32-544"
    }

    fn trusted_container_acl(&self, acl: &ActualAcl) -> bool {
        acl.owner == self.sid && self.trustees_read_only(acl, 0)
    }

    fn trusted_ancestor_acl(&self, acl: &ActualAcl) -> bool {
        // A volume/ancestor may permit creation of other children, such as
        // the standard C:\ root granting create-folder to ordinary users.
        // It may not permit outsiders to delete children or mutate owner,
        // ACL, attributes or reparse state. SYSTEM/admin are host trust.
        self.trusted_host_sid(&acl.owner) && self.trustees_read_only(acl, 2 | 4)
    }

    fn trustees_read_only(&self, acl: &ActualAcl, extra_allowed: u32) -> bool {
        const SAFE_READ_TRAVERSE: u32 = 0xa012_00a9;
        acl.entries.iter().all(|ace| {
            // Standard deny ACEs cannot increase access. Inherit-only
            // ACEs cannot affect this object's ACL; our new files carry
            // a protected DACL and never inherit from the container.
            ace.kind == 1
                || ace.flags & 0x08 != 0
                || self.trusted_host_sid(&ace.sid)
                || ace.mask & !(SAFE_READ_TRAVERSE | extra_allowed) == 0
        })
    }
    pub fn verify_peer(&self, pipe: BorrowedHandle<'_>, peer: PipePeer) -> bool {
        let pipe = pipe.as_raw_handle();
        let Ok((pid, session)) = pipe_identity(pipe, peer) else {
            return false;
        };
        if session != self.session {
            return false;
        }
        let process =
            unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, 0, pid) };
        if process.is_null() {
            return false;
        }
        // Inspect one held process handle, not a second PID lookup.
        let process = unsafe { OwnedHandle::from_raw_handle(process) };
        process_identity(process.as_raw_handle()).is_ok_and(|identity| identity == *self)
            && unsafe { WaitForSingleObject(process.as_raw_handle(), 0) } == WAIT_TIMEOUT
            && pipe_identity(pipe, peer).is_ok_and(|value| value == (pid, session))
    }
    /// Server only: call synchronously after reading a frame, before parsing
    /// or executing. No user operation happens under the writer's identity.
    pub fn verify_last_client_writer(&self, pipe: BorrowedHandle<'_>) -> bool {
        if unsafe { ImpersonateNamedPipeClient(pipe.as_raw_handle()) } == 0 {
            return false;
        }
        let mut token: RawHandle = null_mut();
        let opened =
            unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut token) } != 0;
        // Never return a thread running as an external identity. Failed
        // RevertToSelf is an unrecoverable process security error.
        if unsafe { RevertToSelf() } == 0 {
            std::process::abort();
        }
        if !opened || token.is_null() {
            return false;
        }
        let token = unsafe { OwnedHandle::from_raw_handle(token) };
        token_identity(token.as_raw_handle()).is_ok_and(|identity| identity == *self)
    }
}

struct Ace {
    kind: u8,
    flags: u8,
    mask: u32,
    sid: String,
}

struct ActualAcl {
    owner: String,
    protected: bool,
    entries: Vec<Ace>,
}

fn actual_acl(handle: BorrowedHandle<'_>) -> io::Result<ActualAcl> {
    let bad = || io::Error::other("unverified owner or access control list");
    let (mut owner, mut dacl, mut descriptor) = (null_mut(), null_mut(), null_mut());
    let result = unsafe {
        GetSecurityInfo(
            handle.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut dacl,
            null_mut(),
            &mut descriptor,
        )
    };
    if result != 0 || descriptor.is_null() {
        return Err(bad());
    }
    let descriptor = LocalAllocation(descriptor);
    if owner.is_null() || dacl.is_null() {
        return Err(bad());
    }
    let owner = sid_string(owner)?;
    let (mut control, mut revision) = (0, 0);
    if unsafe { GetSecurityDescriptorControl(descriptor.0, &mut control, &mut revision) } == 0 {
        return Err(bad());
    }
    // The ACL header and ACE pointers are returned by the OS. Check each
    // bounded standard ACE before converting its SID. Unknown ACE types and
    // unrecognized flag bits are not an authorization proof.
    let acl = dacl.cast::<u8>();
    let acl_size = unsafe { u16::from_le_bytes([*acl.add(2), *acl.add(3)]) } as usize;
    let count = unsafe { u16::from_le_bytes([*acl.add(4), *acl.add(5)]) };
    if count == 0 || acl_size < 24 || count as usize > (acl_size - 8) / 16 {
        return Err(bad());
    }
    let mut entries = Vec::with_capacity(count as usize);
    for index in 0..count {
        let mut ace = null_mut();
        if unsafe { GetAce(dacl, index as u32, &mut ace) } == 0 || ace.is_null() {
            return Err(bad());
        }
        let offset = (ace as usize).checked_sub(dacl as usize).ok_or_else(bad)?;
        if offset < 8 || offset > acl_size - 16 {
            return Err(bad());
        }
        let ace = ace.cast::<u8>();
        let kind = unsafe { *ace };
        let flags = unsafe { *ace.add(1) };
        let size = unsafe { u16::from_le_bytes([*ace.add(2), *ace.add(3)]) } as usize;
        let mask =
            unsafe { u32::from_le_bytes([*ace.add(4), *ace.add(5), *ace.add(6), *ace.add(7)]) };
        if size < 16 || offset + size > acl_size || !matches!(kind, 0 | 1) || flags & !0x1f != 0 {
            return Err(bad());
        }
        let sid_subauthorities = unsafe { *ace.add(9) } as usize;
        if 16 + sid_subauthorities * 4 != size {
            return Err(bad());
        }
        entries.push(Ace {
            kind,
            flags,
            mask,
            sid: sid_string(unsafe { ace.add(8).cast() })?,
        });
    }
    Ok(ActualAcl {
        owner,
        protected: control & SE_DACL_PROTECTED != 0,
        entries,
    })
}

#[derive(Clone, Copy)]
pub enum PipePeer {
    Client,
    Server,
}

fn pipe_identity(pipe: RawHandle, peer: PipePeer) -> io::Result<(u32, u32)> {
    let (mut pid, mut session) = (0, 0);
    let ok = unsafe {
        match peer {
            PipePeer::Client => {
                GetNamedPipeClientProcessId(pipe, &mut pid) != 0
                    && GetNamedPipeClientSessionId(pipe, &mut session) != 0
            }
            PipePeer::Server => {
                GetNamedPipeServerProcessId(pipe, &mut pid) != 0
                    && GetNamedPipeServerSessionId(pipe, &mut session) != 0
            }
        }
    };
    if !ok || pid == 0 {
        return Err(io::Error::other("unavailable pipe peer identity"));
    }
    Ok((pid, session))
}
fn process_identity(process: RawHandle) -> io::Result<LogonIdentity> {
    let mut token: RawHandle = null_mut();
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 || token.is_null() {
        return Err(io::Error::last_os_error());
    }
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    token_identity(token.as_raw_handle())
}
fn token_identity(token: RawHandle) -> io::Result<LogonIdentity> {
    let sid = token_sid(token)?;
    let session = unsafe { token_fixed::<u32>(token, TOKEN_SESSION)? };
    let statistics = unsafe { token_fixed::<TokenStatistics>(token, TOKEN_STATISTICS)? };
    Ok(LogonIdentity {
        sid,
        session,
        authentication_id: statistics.authentication_id,
    })
}
/// T must be the fixed Win32 POD corresponding to this info class.
unsafe fn token_fixed<T>(token: RawHandle, class: i32) -> io::Result<T> {
    let mut value = MaybeUninit::<T>::uninit();
    let mut written = 0;
    if unsafe {
        GetTokenInformation(
            token,
            class,
            value.as_mut_ptr().cast(),
            size_of::<T>() as u32,
            &mut written,
        )
    } == 0
        || written as usize != size_of::<T>()
    {
        return Err(io::Error::other("invalid access token data"));
    }
    Ok(unsafe { value.assume_init() })
}
fn token_sid(token: RawHandle) -> io::Result<String> {
    let mut length = 0;
    unsafe { GetTokenInformation(token, TOKEN_USER, null_mut(), 0, &mut length) };
    if !(size_of::<TokenUser>()..=65536).contains(&(length as usize)) {
        return Err(io::Error::other("invalid access token user"));
    }
    // TOKEN_USER points into this aligned allocation.
    let mut bytes = vec![0usize; (length as usize).div_ceil(size_of::<usize>())];
    let mut written = 0;
    if unsafe {
        GetTokenInformation(
            token,
            TOKEN_USER,
            bytes.as_mut_ptr().cast(),
            length,
            &mut written,
        )
    } == 0
        || !(size_of::<TokenUser>()..=length as usize).contains(&(written as usize))
    {
        return Err(io::Error::other("invalid access token user"));
    }
    let user = unsafe { &*bytes.as_ptr().cast::<TokenUser>() };
    let offset = (user.sid as usize)
        .checked_sub(bytes.as_ptr() as usize)
        .filter(|offset| *offset >= size_of::<TokenUser>());
    let Some(offset) = offset else {
        return Err(io::Error::other("invalid access token SID"));
    };
    // SID header: eight bytes, SubAuthorityCount at offset 1.
    if offset
        .checked_add(8)
        .is_none_or(|end| end > written as usize)
    {
        return Err(io::Error::other("invalid access token SID"));
    }
    let count = unsafe { *user.sid.cast::<u8>().add(1) } as usize;
    if offset
        .checked_add(8 + 4 * count)
        .is_none_or(|end| end > written as usize)
        || unsafe { IsValidSid(user.sid) } == 0
        || unsafe { GetLengthSid(user.sid) } as usize != 8 + 4 * count
    {
        return Err(io::Error::other("invalid access token SID"));
    }
    sid_string(user.sid)
}

struct LocalAllocation(*mut c_void);
impl Drop for LocalAllocation {
    fn drop(&mut self) {
        unsafe { LocalFree(self.0) };
    }
}

// Call only for structurally bounded token/ACE SIDs or a valid SID returned
// by GetSecurityInfo.
fn sid_string(sid: *mut c_void) -> io::Result<String> {
    if unsafe { IsValidSid(sid) } == 0 {
        return Err(io::Error::other("invalid SID"));
    }
    let mut text = null_mut();
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 || text.is_null() {
        return Err(io::Error::last_os_error());
    }
    let text_allocation = LocalAllocation(text.cast());
    let result = (0..256)
        .find(|index| unsafe { *text.add(*index) == 0 })
        .and_then(|length| {
            String::from_utf16(unsafe { std::slice::from_raw_parts(text, length) }).ok()
        });
    drop(text_allocation);
    let sid = result.ok_or_else(|| io::Error::other("invalid SID string"))?;
    if !sid.starts_with("S-1-") || !sid[2..].bytes().all(|b| b.is_ascii_digit() || b == b'-') {
        return Err(io::Error::other("invalid SID string"));
    }
    Ok(sid)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trusted_profile_acl_rejects_other_owners_and_each_write_like_right() {
        let identity = LogonIdentity {
            sid: "S-1-5-21-1000".into(),
            session: 1,
            authentication_id: Luid { low: 4, high: 0 },
        };
        let mut acl = ActualAcl {
            owner: identity.sid.clone(),
            protected: false,
            entries: vec![
                Ace {
                    kind: 0,
                    flags: 0,
                    sid: identity.sid.clone(),
                    mask: 0x001f_01ff,
                },
                Ace {
                    kind: 0,
                    flags: 0x10,
                    sid: "S-1-5-18".into(),
                    mask: 0x001f_01ff,
                },
                Ace {
                    kind: 0,
                    flags: 0x10,
                    sid: "S-1-5-32-544".into(),
                    mask: 0x001f_01ff,
                },
                Ace {
                    kind: 0,
                    flags: 0x10,
                    sid: "S-1-1-0".into(),
                    mask: 0xa012_00a9,
                },
                Ace {
                    kind: 0,
                    flags: 0x08,
                    sid: "S-1-3-0".into(),
                    mask: 0x001f_01ff,
                },
            ],
        };
        assert!(identity.trusted_container_acl(&acl));
        for right in [
            2,
            4,
            0x10,
            0x40,
            0x100,
            0x0001_0000,
            0x0004_0000,
            0x0008_0000,
            0x1000_0000,
            0x4000_0000,
        ] {
            acl.entries[3].mask = 0xa012_00a9 | right;
            assert!(
                !identity.trusted_container_acl(&acl),
                "other trustee right {right:x}"
            );
        }
        acl.entries[3].mask = 0xa012_00a9;
        acl.owner = "S-1-5-21-1001".into();
        assert!(!identity.trusted_container_acl(&acl));
        assert!(!identity.trusted_ancestor_acl(&acl));
        acl.owner = "S-1-5-18".into();
        acl.entries[3].mask |= 4;
        assert!(identity.trusted_ancestor_acl(&acl));
        acl.entries[3].mask |= 0x0004_0000;
        assert!(!identity.trusted_ancestor_acl(&acl));
    }

    #[test]
    fn exact_logon_policy_distinguishes_user_session_and_authentication_id() {
        let same = LogonIdentity {
            sid: "S-1-5-21-1000".into(),
            session: 1,
            authentication_id: Luid { low: 4, high: 0 },
        };
        assert_eq!(
            same.pipe_sddl(),
            "O:S-1-5-21-1000D:P(A;;GRGW;;;S-1-5-21-1000)"
        );
        assert_ne!(
            same,
            LogonIdentity {
                sid: "S-1-5-21-1001".into(),
                ..same.clone()
            }
        );
        assert_ne!(
            same,
            LogonIdentity {
                session: 2,
                ..same.clone()
            }
        );
        assert_ne!(
            same,
            LogonIdentity {
                authentication_id: Luid { low: 5, high: 0 },
                ..same.clone()
            }
        );
    }
}
