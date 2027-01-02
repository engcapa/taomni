//! Effective network access is measured with an identification-only token.
//! The two empty startup folders never inherit access to the user's profile.
use super::{Runtime, failed};
use sha1::{Digest, Sha1};
use std::{
    io,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::Command,
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::{HANDLE, LocalFree},
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            GetNamedSecurityInfoW, SE_FILE_OBJECT,
        },
        Isolation::DeriveAppContainerSidFromAppContainerName,
        *,
    },
    System::{
        SystemInformation::GetSystemDirectoryW,
        Threading::{CREATE_NO_WINDOW, GetCurrentProcess, OpenProcessToken},
    },
};

const INSTALL: &str = "S-1-15-3-1024-2302894289-466761758-1166120688-1039016420-2430351297-4240214049-4028510897-3317428798";

fn token(process: HANDLE, access: u32) -> io::Result<OwnedHandle> {
    let mut raw = null_mut();
    // SAFETY: the caller keeps process live and OpenProcessToken returns a new handle.
    unsafe {
        if OpenProcessToken(process, access, &mut raw) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(OwnedHandle::from_raw_handle(raw))
    }
}

fn fixed_size(kind: TOKEN_INFORMATION_CLASS) -> Option<usize> {
    if [TokenSessionId, TokenUIAccess, TokenIsAppContainer].contains(&kind) {
        Some(size_of::<u32>())
    } else if kind == TokenElevation {
        Some(size_of::<TOKEN_ELEVATION>())
    } else if kind == TokenStatistics {
        Some(size_of::<TOKEN_STATISTICS>())
    } else {
        None
    }
}

fn info(handle: &OwnedHandle, kind: TOKEN_INFORMATION_CLASS) -> io::Result<Box<[usize; 256]>> {
    let mut buffer = Box::new([0usize; 256]);
    // Only variable-size classes need room for trailing data such as SIDs.
    // Query scalar fields and statistics with the actual Win32 ABI size.
    let fixed = fixed_size(kind);
    let capacity = size_of_val(&*buffer);
    let size = fixed.unwrap_or(capacity);
    if size > capacity {
        return Err(failed());
    }
    let mut returned = 0;
    // SAFETY: aligned storage remains on the heap for embedded SID pointers.
    if unsafe {
        GetTokenInformation(
            handle.as_raw_handle(),
            kind,
            buffer.as_mut_ptr().cast(),
            size as u32,
            &mut returned,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    if returned < 4 || returned as usize > size || fixed.is_some_and(|n| n != returned as usize) {
        return Err(failed());
    }
    Ok(buffer)
}

fn sid_text(sid: PSID) -> io::Result<String> {
    let mut out = null_mut();
    // SAFETY: Windows owns the input SID inside its still-live token buffer
    // or allocation. ConvertSidToStringSidW allocates a terminated LocalAlloc string.
    unsafe {
        if sid.is_null() || IsValidSid(sid) == 0 || ConvertSidToStringSidW(sid, &mut out) == 0 {
            return Err(failed());
        }
        let mut length = 0;
        while *out.add(length) != 0 {
            length += 1;
        }
        let value =
            String::from_utf16(std::slice::from_raw_parts(out, length)).map_err(io::Error::other);
        LocalFree(out.cast());
        value
    }
}

mod profile;
#[cfg(all(
    feature = "windows-cef-comparison",
    not(feature = "windows-cef-release")
))]
pub(super) mod token_probe;
pub(super) struct PackageSid(String, profile::Profile);
impl PackageSid {
    pub(super) fn leave_for_recovery(&mut self) {
        self.1.leave_for_recovery();
    }

    pub(super) fn folder(&self) -> &Path {
        self.1.folder()
    }
    pub(super) fn retire(self) -> io::Result<()> {
        self.1.retire()
    }
}

fn package_id(exe: &Path) -> io::Result<String> {
    let path = super::super::job::local_name(exe)?;
    // Chromium's profile naming convention. Not used to authenticate bytes.
    Ok(format!(
        "cr.sb.net{:X}",
        Sha1::digest(path.to_str().ok_or_else(failed)?.as_bytes())
    ))
}

pub(super) fn retire_interrupted(
    exe: &Path,
    verify: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    profile::retire_interrupted(&package_id(exe)?, verify)
}

fn package(exe: &Path) -> io::Result<PackageSid> {
    let id = package_id(exe)?;
    let name: Vec<_> = id.encode_utf16().chain([0]).collect();
    let mut sid = null_mut();
    // SAFETY: a terminated profile name and a matching FreeSid on success.
    unsafe {
        if DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &mut sid) != 0 {
            return Err(failed());
        }
        let result = sid_text(sid);
        FreeSid(sid);
        let sid = result?;
        let profile = profile::Profile::new(&id, &sid)?;
        Ok(PackageSid(sid, profile))
    }
}

fn grant(path: &Path, sids: &[&str], inherit: bool) -> io::Result<()> {
    let mut buf = [0u16; 512];
    // SAFETY: the capacity passed to Windows is in wide characters.
    let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if len == 0 || len >= buf.len() {
        return Err(failed());
    }
    let system = PathBuf::from(String::from_utf16(&buf[..len]).map_err(io::Error::other)?);
    let mut command = Command::new(system.join("icacls.exe"));
    let rights = if inherit { "(OI)(CI)(RX)" } else { "(RX)" };
    command
        .arg(super::super::job::local_name(path)?)
        .arg("/grant");
    for sid in sids {
        command.arg(format!("*{sid}:{rights}"));
    }
    let out = command
        .current_dir(&system)
        .env_clear()
        .env("SystemRoot", system.parent().ok_or_else(failed)?)
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    if !out.status.success() {
        return Err(failed());
    }
    Ok(())
}

pub(super) fn prepare(dir: &Path, start: &Path, name: &str) -> io::Result<PackageSid> {
    let sid = package(&dir.join(name))?;
    // SAFETY: the process pseudo-handle is valid in this process.
    let user = token(unsafe { GetCurrentProcess() }, TOKEN_QUERY)?;
    let data = info(&user, TokenUser)?;
    let uid = sid_text(data[0] as PSID)?;
    grant(dir, &[INSTALL, &uid], true)?;
    for path in [start.to_owned(), start.join("Dictionaries")] {
        grant(&path, &[&sid.0], false)?;
    }
    Ok(sid)
}

struct Descriptor(PSECURITY_DESCRIPTOR);
impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: both descriptor producers below return LocalAlloc memory.
        unsafe {
            LocalFree(self.0);
        }
    }
}
fn allowed(query: &OwnedHandle, descriptor: &Descriptor, access: u32) -> io::Result<bool> {
    let mapping = GENERIC_MAPPING {
        GenericRead: 0x120089,
        GenericWrite: 0x120116,
        GenericExecute: 0x1200a0,
        GenericAll: 0x1f01ff,
    };
    let mut privileges = [0u64; 64];
    let mut len = size_of_val(&privileges) as u32;
    let (mut granted, mut ok) = (0, 0);
    // SAFETY: the descriptor and identification token are live. The writable
    // privilege buffer is aligned and its length is expressed in bytes.
    if unsafe {
        AccessCheck(
            descriptor.0,
            query.as_raw_handle(),
            access,
            &mapping,
            privileges.as_mut_ptr().cast(),
            &mut len,
            &mut granted,
            &mut ok,
        )
    } == 0
        || granted != if ok != 0 { access } else { 0 }
    {
        return Err(failed());
    }
    Ok(ok != 0)
}

fn group(query: &OwnedHandle, sid: Option<&str>) -> io::Result<bool> {
    let mut acl = String::from("O:SYG:SYD:(A;;0x1;;;WD)");
    if let Some(sid) = sid {
        acl.push_str(&format!("(A;;0x1;;;{sid})"));
    }
    let text: Vec<_> = acl.encode_utf16().chain([0]).collect();
    let mut descriptor = null_mut();
    // SAFETY: bounded locally constructed SDDL is NUL terminated.
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            text.as_ptr(),
            1,
            &mut descriptor,
            null_mut(),
        )
    } == 0
    {
        return Err(failed());
    }
    allowed(query, &Descriptor(descriptor), 1)
}

fn check_path(query: &OwnedHandle, path: &Path, read: bool) -> io::Result<()> {
    let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut descriptor = null_mut();
    // SAFETY: retrieve only owner, primary group and DACL from this installation.
    if unsafe {
        GetNamedSecurityInfoW(
            name.as_ptr(),
            SE_FILE_OBJECT,
            7,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        )
    } != 0
    {
        return Err(failed());
    }
    let sd = Descriptor(descriptor);
    for access in [1, 0x1200a9] {
        if allowed(query, &sd, access)? != read {
            return Err(failed());
        }
    }
    for access in [2, 4, 16, 64, 256, 0x10000, 0x40000, 0x80000] {
        if allowed(query, &sd, access)? {
            return Err(failed());
        }
    }
    Ok(())
}

fn standard_container(primary: &OwnedHandle, runtime: &Runtime, profile: &Path) -> io::Result<()> {
    let data = info(primary, TokenAppContainerSid)?;
    let sid = sid_text(data[0] as PSID)?;
    if sid != runtime.sid.0 {
        return Err(failed());
    }
    match info(primary, TokenIsLessPrivilegedAppContainer) {
        Ok(data) if data[0] == 0 => (),
        Err(e) if e.raw_os_error() == Some(87) => (), // Older API. Require the effective access checks below.
        _ => return Err(failed()),
    }
    let mut raw = null_mut();
    // SAFETY: SecurityIdentification can only be used to evaluate access.
    let query = unsafe {
        if DuplicateToken(primary.as_raw_handle(), SecurityIdentification, &mut raw) == 0 {
            return Err(failed());
        }
        OwnedHandle::from_raw_handle(raw)
    };
    if group(&query, None)?
        || !group(&query, Some(&sid))?
        || !group(&query, Some("S-1-15-2-1"))?
        || !group(&query, Some("S-1-15-2-2"))?
    {
        return Err(failed());
    }
    for file in [
        "taomni_browser.exe",
        "taomni_browser.dll",
        "chrome_elf.dll",
        "libcef.dll",
    ] {
        check_path(&query, &runtime.directory.join(file), true)?;
    }
    check_path(&query, &runtime.directory, true)?;
    check_path(&query, &runtime.startup, true)?;
    check_path(&query, &runtime.startup.join("Dictionaries"), true)?;
    check_path(&query, runtime.work(), false)?;
    check_path(&query, profile, false)?;
    check_path(&query, &profile.join("Local State"), false)
}

pub(super) fn child(
    process: &OwnedHandle,
    role: u8,
    runtime: &Runtime,
    profile: &Path,
) -> io::Result<()> {
    let handle = token(
        process.as_raw_handle(),
        TOKEN_QUERY | if role == b'n' { TOKEN_DUPLICATE } else { 0 },
    )?;
    let integrity = info(&handle, TokenIntegrityLevel)?;
    let label = sid_text(integrity[0] as PSID)?;
    let level: u32 = label
        .strip_prefix("S-1-16-")
        .ok_or_else(failed)?
        .parse()
        .map_err(|_| failed())?;
    let container = info(&handle, TokenIsAppContainer)?[0];
    match role {
        b'n' if level <= 4096 && container == 1 => standard_container(&handle, runtime, profile),
        // A freshly spawned renderer can still be applying its lockdown
        // token. Only the caller with a pending launch may wait for it.
        b'r' if container == 0 && level > 0 => Err(io::ErrorKind::WouldBlock.into()),
        b'g' | b'r' | b's' | b'a' | b'v'
            if container == 0
                && level
                    <= if matches!(role, b'g' | b'a' | b'v') {
                        4096
                    } else {
                        0
                    } =>
        {
            // SAFETY: query the held child token only.
            if unsafe { IsTokenRestricted(handle.as_raw_handle()) } == 0 {
                return Err(failed());
            }
            Ok(())
        }
        _ => Err(failed()),
    }
}

// A diagnostic must actually be unsandboxed, under the same interactive
// logon as this host. This is never a fallback for child() when lockdown
// fails. Every member, including the initial browser, is checked repeatedly.
#[derive(Debug, PartialEq, Eq)]
struct InteractiveToken {
    user: String,
    session: u32,
    logon: (i32, u32),
    integrity: String,
    elevated: bool,
}

fn interactive(process: HANDLE) -> io::Result<InteractiveToken> {
    let token = token(process, TOKEN_QUERY)?;
    let user = info(&token, TokenUser)?;
    let level = info(&token, TokenIntegrityLevel)?;
    let stats = info(&token, TokenStatistics)?;
    // SAFETY: GetTokenInformation(TokenStatistics) returned its fixed struct
    // into aligned, owned storage. AuthenticationId identifies the logon.
    let logon = unsafe { &*stats.as_ptr().cast::<TOKEN_STATISTICS>() }.AuthenticationId;
    let identity = InteractiveToken {
        user: sid_text(user[0] as PSID)?,
        session: info(&token, TokenSessionId)?[0] as u32,
        logon: (logon.HighPart, logon.LowPart),
        integrity: sid_text(level[0] as PSID)?,
        elevated: info(&token, TokenElevation)?[0] != 0,
    };
    let medium = identity.integrity == "S-1-16-8192" && !identity.elevated;
    // Only the isolated comparison package can observe an already elevated
    // disposable runner. No production caller can request or gain elevation.
    let lab = cfg!(feature = "windows-cef-comparison")
        && !cfg!(feature = "windows-cef-release")
        && identity.integrity == "S-1-16-12288"
        && identity.elevated;
    if !(medium || lab)
        || identity.session == 0
        || identity.logon == (0, 0)
        || matches!(identity.user.as_str(), "S-1-5-18" | "S-1-5-19" | "S-1-5-20")
        || info(&token, TokenIsAppContainer)?[0] != 0
        || info(&token, TokenUIAccess)?[0] != 0
        // SAFETY: token is an owned, live query handle.
        || unsafe { IsTokenRestricted(token.as_raw_handle()) } != 0
    {
        return Err(failed());
    }
    Ok(identity)
}

pub(super) fn interactive_host() -> bool {
    // SAFETY: a process pseudo-handle remains valid in this caller.
    interactive(unsafe { GetCurrentProcess() }).is_ok()
}

pub(super) fn diagnostic(process: &OwnedHandle) -> io::Result<()> {
    // SAFETY: compare the live, held child to this process. No impersonation.
    if interactive(process.as_raw_handle())? != interactive(unsafe { GetCurrentProcess() })? {
        return Err(failed());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_fixed_interactive_fields_at_their_native_sizes() {
        // SAFETY: GetCurrentProcess returns the current process pseudo-handle.
        let handle = token(unsafe { GetCurrentProcess() }, TOKEN_QUERY).unwrap();
        for kind in [
            TokenSessionId,
            TokenUIAccess,
            TokenElevation,
            TokenIsAppContainer,
        ] {
            assert_eq!(fixed_size(kind), Some(4));
            let field = info(&handle, kind).unwrap();
            assert!(u32::try_from(field[0]).is_ok());
        }
        assert_eq!(
            fixed_size(TokenStatistics),
            Some(size_of::<TOKEN_STATISTICS>())
        );
        let _ = info(&handle, TokenStatistics).unwrap();
        for kind in [TokenUser, TokenIntegrityLevel] {
            assert_eq!(fixed_size(kind), None);
            let data = info(&handle, kind).unwrap();
            assert!(sid_text(data[0] as PSID).is_ok());
        }
    }
}
