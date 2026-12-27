//! Local named-pipe peer identity from OS tokens, never caller assertions.
//! This is not isolation from the same logon user.
use std::{
    ffi::c_void,
    io,
    mem::{MaybeUninit, size_of},
    os::windows::io::{AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle, RawHandle},
    ptr::null_mut,
};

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
        let (mut owner, mut dacl, mut descriptor) = (null_mut(), null_mut(), null_mut());
        let result = unsafe {
            GetSecurityInfo(
                pipe.as_raw_handle(),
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
            return false;
        }
        let descriptor = LocalAllocation(descriptor);
        if owner.is_null() || dacl.is_null() || sid_string(owner).ok().as_ref() != Some(&self.sid) {
            return false;
        }
        let (mut control, mut revision) = (0, 0);
        if unsafe { GetSecurityDescriptorControl(descriptor.0, &mut control, &mut revision) } == 0
            || control & SE_DACL_PROTECTED == 0
        {
            return false;
        }
        // SECURITY_DESCRIPTOR fields from kernel GetSecurityInfo are valid.
        // ACL header: revision/reserved/size/ACE count/reserved.
        let acl = dacl.cast::<u8>();
        let acl_size = unsafe { u16::from_le_bytes([*acl.add(2), *acl.add(3)]) } as usize;
        let count = unsafe { u16::from_le_bytes([*acl.add(4), *acl.add(5)]) };
        if count != 1 || acl_size < 8 + 8 + 8 {
            return false;
        }
        let mut ace = null_mut();
        if unsafe { GetAce(dacl, 0, &mut ace) } == 0 || ace.is_null() {
            return false;
        }
        let offset = (ace as usize).checked_sub(dacl as usize);
        if !offset.is_some_and(|offset| offset >= 8 && offset <= acl_size - 16) {
            return false;
        }
        let ace = ace.cast::<u8>();
        let size = unsafe { u16::from_le_bytes([*ace.add(2), *ace.add(3)]) } as usize;
        let mask =
            unsafe { u32::from_le_bytes([*ace.add(4), *ace.add(5), *ace.add(6), *ace.add(7)]) };
        if size < 16 || offset.unwrap() + size > acl_size
            || unsafe { *ace } != 0 // ACCESS_ALLOWED_ACE_TYPE
            || unsafe { *ace.add(1) } != 0 // no inherited/inheritable ACE
            || !matches!(mask, FILE_GENERIC_READ_WRITE | GENERIC_READ_WRITE)
        {
            return false;
        }
        // ACCESS_ALLOWED_ACE SidStart at byte 8. Check the bounded SID
        // before passing it to the OS conversion routine.
        let count = unsafe { *ace.add(9) } as usize;
        if 8 + 8 + count * 4 != size {
            return false;
        }
        sid_string(unsafe { ace.add(8).cast() }).ok().as_ref() == Some(&self.sid)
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
