//! Windows objects are always owned. The only SID accepted for this check
//! comes from creating a fresh profile, never a path or caller-supplied SID.
use super::{Result, require, wide};
use std::{
    ffi::c_void,
    mem::size_of,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, LocalFree},
    Security::{
        Authorization::ConvertSidToStringSidW,
        EqualSid, FreeSid, GetTokenInformation, IsValidSid,
        Isolation::{CreateAppContainerProfile, DeleteAppContainerProfile},
        PSID, TOKEN_APPCONTAINER_INFORMATION, TOKEN_INFORMATION_CLASS, TOKEN_QUERY, TOKEN_USER,
        TokenAppContainerSid, TokenCapabilities, TokenIsAppContainer,
        TokenIsLessPrivilegedAppContainer, TokenUser,
    },
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};

pub(super) struct Owned(pub HANDLE);
// SAFETY: this is the sole owner of a non-thread-affine kernel handle.
// The handle is only closed by Drop. No shared access is provided.
unsafe impl Send for Owned {}
impl Owned {
    pub(super) fn handle(raw: HANDLE) -> Result<Self> {
        require(!raw.is_null() && raw != INVALID_HANDLE_VALUE)?;
        Ok(Self(raw))
    }
}
impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: constructed only from a newly opened kernel handle.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

pub(super) struct Profile {
    name: Vec<u16>,
    sid: PSID,
    registered: bool,
}
// SAFETY: the profile owns its SID allocation and name. No other thread
// uses those pointers after CreateProcessW returns. Drop deletes by name.
unsafe impl Send for Profile {}
impl Profile {
    pub(super) fn new() -> Result<Self> {
        let name = wide(&format!("Taomni.Probe.{}", uuid::Uuid::new_v4().simple()))?;
        let mut sid = null_mut();
        // No capabilities, credentials, persistent identity or named IPC.
        let hr = unsafe {
            CreateAppContainerProfile(
                name.as_ptr(),
                name.as_ptr(),
                name.as_ptr(),
                null(),
                0,
                &mut sid,
            )
        };
        require(hr == 0)?;
        let profile = Self {
            name,
            sid,
            registered: true,
        };
        require(!sid.is_null() && unsafe { IsValidSid(sid) } != 0)?;
        Ok(profile)
    }
    pub(super) fn sid(&self) -> PSID {
        self.sid
    }
    pub(super) fn text(&self) -> Result<String> {
        sid_text(self.sid)
    }
    pub(super) fn remove(&mut self) -> bool {
        if self.registered && unsafe { DeleteAppContainerProfile(self.name.as_ptr()) } == 0 {
            self.registered = false;
        }
        !self.registered
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        let _ = self.remove();
        if !self.sid.is_null() {
            unsafe {
                FreeSid(self.sid);
            }
        }
    }
}

fn sid_text(sid: PSID) -> Result<String> {
    let mut raw = null_mut();
    require(!sid.is_null() && unsafe { ConvertSidToStringSidW(sid, &mut raw) } != 0)?;
    // The API allocates a NUL-terminated SID string and never returns
    // caller-controlled SDDL text.
    let mut len = 0;
    while unsafe { *raw.add(len) } != 0 {
        len += 1;
    }
    let text = String::from_utf16(unsafe { std::slice::from_raw_parts(raw, len) });
    unsafe {
        LocalFree(raw.cast());
    }
    let text = text.map_err(|_| ())?;
    require(
        text.starts_with("S-1-") && text[4..].bytes().all(|c| c.is_ascii_digit() || c == b'-'),
    )?;
    Ok(text)
}

struct Token(Owned);
impl Token {
    fn open(process: HANDLE) -> Result<Self> {
        let mut token = null_mut();
        require(unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } != 0)?;
        Ok(Self(Owned::handle(token)?))
    }
    fn info(&self, kind: TOKEN_INFORMATION_CLASS, minimum: usize) -> Result<Vec<usize>> {
        let mut size = 0;
        unsafe {
            GetTokenInformation(self.0.0, kind, null_mut(), 0, &mut size);
        }
        require((minimum..=65536).contains(&(size as usize)))?;
        let mut words = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
        let mut written = 0;
        let ok = unsafe {
            GetTokenInformation(
                self.0.0,
                kind,
                words.as_mut_ptr().cast::<c_void>(),
                size,
                &mut written,
            )
        };
        require(ok != 0 && written as usize >= minimum && written <= size)?;
        Ok(words)
    }
    fn word(&self, kind: TOKEN_INFORMATION_CLASS) -> Result<u32> {
        let data = self.info(kind, size_of::<u32>())?;
        Ok(unsafe { *data.as_ptr().cast::<u32>() })
    }
}

pub(super) fn current_user() -> Result<String> {
    let t = Token::open(unsafe { GetCurrentProcess() })?;
    let raw = t.info(TokenUser, size_of::<TOKEN_USER>())?;
    let user = unsafe { &*raw.as_ptr().cast::<TOKEN_USER>() };
    sid_text(user.User.Sid)
}

/// Verify the real suspended child token before releasing any instruction.
/// The child repeats the restricted-token checks before touching its samples.
pub(super) fn restricted(process: HANDLE, expected: Option<PSID>) -> Result<()> {
    let t = Token::open(process)?;
    require(
        t.word(TokenIsAppContainer)? == 1
            && t.word(TokenIsLessPrivilegedAppContainer)? == 1
            && t.word(TokenCapabilities)? == 0,
    )?;
    let raw = t.info(
        TokenAppContainerSid,
        size_of::<TOKEN_APPCONTAINER_INFORMATION>(),
    )?;
    let sid = unsafe { (*raw.as_ptr().cast::<TOKEN_APPCONTAINER_INFORMATION>()).TokenAppContainer };
    require(!sid.is_null() && unsafe { IsValidSid(sid) } != 0)?;
    if let Some(expected) = expected {
        require(unsafe { EqualSid(expected, sid) } != 0)?;
    }
    Ok(())
}
