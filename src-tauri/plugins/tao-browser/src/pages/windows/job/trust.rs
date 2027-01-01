//! Recheck the locked browser image with Windows at launch. Package origin,
//! permitted signer and exact inventory still belong to the signed installer.
use super::failed;
use crate::pages::contexts::same;
use std::{
    fs::File,
    io,
    os::windows::{ffi::OsStrExt, io::AsRawHandle},
    path::Path,
};
use windows_sys::Win32::{
    Foundation::INVALID_HANDLE_VALUE,
    Security::WinTrust::{
        WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
        WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_FILE, WTD_DISABLE_MD2_MD4, WTD_STATEACTION_IGNORE,
        WTD_UI_NONE, WinVerifyTrust,
    },
};

pub(super) fn verify(path: &Path, locked: &File) -> io::Result<()> {
    if !path.is_absolute() || !same(locked, &File::open(path)?)? {
        return Err(failed());
    }
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: name.as_ptr(),
        hFile: locked.as_raw_handle(),
        ..Default::default()
    };
    // The provider returns its verdict synchronously. No state is retained.
    // No dialogs, URL retrieval or retry.
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        dwStateAction: WTD_STATEACTION_IGNORE,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_DISABLE_MD2_MD4,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: the terminated path, file descriptor and borrowed handle all
    // live through this call. The selected union member is WINTRUST_FILE_INFO.
    let status =
        unsafe { WinVerifyTrust(INVALID_HANDLE_VALUE, &mut action, (&raw mut data).cast()) };
    // WinVerifyTrust returns LONG, with only an exact zero denoting success.
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::{
        Foundation::TRUST_E_NOSIGNATURE, System::SystemInformation::GetSystemDirectoryW,
    };

    #[test]
    fn verify_inbox_signature_offline_and_reject_wrong_handle_or_unsigned_image() {
        let mut directory = [0u16; 512];
        // SAFETY: directory is writable for the specified character count.
        let len = unsafe { GetSystemDirectoryW(directory.as_mut_ptr(), directory.len() as u32) };
        assert!((1..directory.len() as u32).contains(&len));
        let directory = String::from_utf16(&directory[..len as usize]).unwrap();
        // Read the system trust provider as data. Do not copy or launch it.
        let source = Path::new(&directory).join("wintrust.dll");
        let signed = File::open(&source).unwrap();
        let peer = std::env::current_exe().unwrap();
        let unsigned = File::open(&peer).unwrap();
        verify(&source, &signed).expect("Windows system image must have a trusted signature");
        assert!(verify(&source, &unsigned).is_err());
        assert!(verify(&peer, &signed).is_err());
        assert_eq!(
            verify(&peer, &unsigned).unwrap_err().raw_os_error(),
            Some(TRUST_E_NOSIGNATURE)
        );
    }
}
