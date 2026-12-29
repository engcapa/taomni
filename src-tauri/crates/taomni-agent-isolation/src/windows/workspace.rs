//! The content is published by one handle-bound DACL update. The host
//! owner keeps control and the measured package receives read access.
//! No directory mount or host handle is sent.
use super::{
    CREATE_NEW, CreateFileW, Descriptor, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, File,
    GENERIC_WRITE, INVALID_HANDLE_VALUE, Result, Stage, matches_digest, null_mut, require, token,
    wide,
};
use sha2::{Digest, Sha256};
use std::io::{Seek, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use windows_sys::Win32::{
    Foundation::{GENERIC_READ, LocalFree},
    Security::{
        Authorization::ConvertSecurityDescriptorToStringSecurityDescriptorW,
        DACL_SECURITY_INFORMATION, GetKernelObjectSecurity, GetSecurityDescriptorControl,
        PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SE_DACL_PROTECTED,
        SetKernelObjectSecurity,
    },
    Storage::FileSystem::{
        DELETE, FILE_APPEND_DATA, FILE_ATTRIBUTE_TEMPORARY, FILE_EXECUTE,
        FILE_FLAG_DELETE_ON_CLOSE, FILE_WRITE_ATTRIBUTES, FILE_WRITE_DATA, FILE_WRITE_EA,
        WRITE_DAC, WRITE_OWNER,
    },
};

const SNAPSHOT: &str = "reviewed-workspace.json";
const MAX_BYTES: usize = 128 * 1024;

fn protected_dacl(descriptor: PSECURITY_DESCRIPTOR) -> Result<Vec<u16>> {
    let (mut control, mut revision) = (0, 0);
    // SAFETY: both callers supply complete live kernel or SDDL descriptors.
    require(
        unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) } != 0
            && control & SE_DACL_PROTECTED != 0,
    )?;
    let mut value = null_mut();
    let mut words = 0;
    // SAFETY: Windows allocates a bounded SDDL representation on success.
    require(
        unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                descriptor,
                1,
                DACL_SECURITY_INFORMATION,
                &mut value,
                &mut words,
            )
        } != 0
            && !value.is_null(),
    )?;
    let output = if (1..=8192).contains(&words) {
        // SAFETY: the buffer has the reported UTF-16 length and remains
        // allocated up to the matching LocalFree below.
        Ok(unsafe { std::slice::from_raw_parts(value, words as usize) }.to_vec())
    } else {
        Err(())
    };
    unsafe {
        LocalFree(value.cast());
    }
    output
}

fn exact(file: &File, expected: &Descriptor) -> Result<()> {
    let mut storage = [0u32; 2048];
    let mut used = 0;
    let bytes = std::mem::size_of_val(&storage) as u32;
    let raw = storage.as_mut_ptr().cast();
    // SAFETY: ask about the still-owned handle. The aligned output buffer
    // is writable for exactly bytes and is used only after success.
    require(
        unsafe {
            GetKernelObjectSecurity(
                file.as_raw_handle(),
                DACL_SECURITY_INFORMATION,
                raw,
                bytes,
                &mut used,
            )
        } != 0
            && (1..=bytes).contains(&used),
    )?;
    require(protected_dacl(raw)? == protected_dacl(expected.0)?)
}

impl Stage {
    pub(in crate::windows) fn publish_snapshot(
        &mut self,
        package: &str,
        bytes: &[u8],
        approve: impl FnOnce(&mut dyn FnMut() -> bool) -> bool,
    ) -> Result<()> {
        require(!self.removed && (1..=MAX_BYTES).contains(&bytes.len()))?;
        let owner = token::current_user()?;
        // An explicit OWNER RIGHTS entry avoids implicit WRITE_DAC for
        // a restricted token sharing the desktop user's owner SID.
        let private = Descriptor::from_sddl(&format!(
            "D:P(D;;FA;;;{package})(A;;RC;;;OW)(A;;FA;;;{owner})"
        ))?;
        // FR is FILE_GENERIC_READ. There is no execute, write, delete,
        // permission change or inherited access for the package SID.
        let denied = DELETE
            | WRITE_DAC
            | WRITE_OWNER
            | FILE_WRITE_ATTRIBUTES
            | FILE_APPEND_DATA
            | FILE_EXECUTE
            | FILE_WRITE_EA
            | FILE_WRITE_DATA;
        let read = Descriptor::from_sddl(&format!(
            "D:P(D;;0x{denied:08x};;;{package})(A;;RC;;;OW)(A;;FA;;;{owner})(A;;FR;;;{package})"
        ))?;
        let path = wide(self.root.join(SNAPSHOT).to_str().ok_or(())?)?;
        // The probe has already exited and the job holds one process.
        // The stage root is pinned and its contents cannot be replaced.
        let raw = unsafe {
            CreateFileW(
                path.as_ptr(),
                GENERIC_READ | GENERIC_WRITE | WRITE_DAC | DELETE,
                FILE_SHARE_READ,
                &private.attrs(),
                CREATE_NEW,
                FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_DELETE_ON_CLOSE | FILE_FLAG_OPEN_REPARSE_POINT,
                null_mut(),
            )
        };
        require(raw != INVALID_HANDLE_VALUE && !raw.is_null())?;
        // SAFETY: CreateFileW created one unshared host handle, owned here.
        let mut file = unsafe { File::from_raw_handle(raw) };
        exact(&file, &private)?;
        file.write_all(bytes).map_err(|_| ())?;
        file.sync_all().map_err(|_| ())?;
        require(file.metadata().map_err(|_| ())?.len() == bytes.len() as u64)?;
        file.rewind().map_err(|_| ())?;
        matches_digest(&file, &hex::encode(Sha256::digest(bytes)))?;

        let mut published = false;
        let mut invoked = false;
        let permit = approve(&mut || {
            if invoked {
                return false;
            }
            invoked = true;
            // SAFETY: the same new file and the descriptor outlive this
            // synchronous call. Only its DACL changes. No path is reopened.
            published = unsafe {
                SetKernelObjectSecurity(
                    file.as_raw_handle(),
                    DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                    read.0,
                )
            } != 0
                && exact(&file, &read).is_ok();
            published
        });
        require(permit && published)?;
        // The original handle excludes concurrent writes and renames.
        // Closing the last handle deletes the file, including on crash.
        // Stage::remove verifies that the entire private directory is gone.
        self.handles.push(file);
        Ok(())
    }
}
