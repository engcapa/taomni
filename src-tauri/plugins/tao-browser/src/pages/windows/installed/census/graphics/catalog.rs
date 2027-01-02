//! Some inbox Windows graphics images have no embedded Authenticode block.
//! Accept only a trusted system catalog over the held file's SHA-256 member.
//! This path is private to the fixed graphics allowlist, never executable or
//! plugin installation trust.
use super::failed;
use std::{
    fs::File,
    io,
    os::windows::{ffi::OsStrExt, io::AsRawHandle},
    path::Path,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::INVALID_HANDLE_VALUE,
    Security::{Cryptography::Catalog::*, WinTrust::*},
};

struct Catalog {
    admin: isize,
    item: isize,
}
impl Drop for Catalog {
    fn drop(&mut self) {
        // SAFETY: each acquired context is owned by this value.
        unsafe {
            if self.item != 0 {
                CryptCATAdminReleaseCatalogContext(self.admin, self.item, 0);
            }
            CryptCATAdminReleaseContext(self.admin, 0);
        }
    }
}

pub(super) fn verify(path: &Path, locked: &File) -> io::Result<()> {
    if !crate::pages::contexts::same(locked, &File::open(path)?)? {
        return Err(failed());
    }
    let mut admin = 0;
    // SAFETY: use the default Windows system catalog policy with SHA-256.
    if unsafe {
        CryptCATAdminAcquireContext2(&mut admin, null(), windows_sys::w!("SHA256"), null(), 0)
    } == 0
        || admin == 0
    {
        return Err(failed());
    }
    let mut catalog = Catalog { admin, item: 0 };
    let mut digest = [0u8; 32];
    let mut len = digest.len() as u32;
    // SAFETY: the locked file stays open. The provider receives storage for
    // exactly one SHA-256 hash and must return that exact length.
    if unsafe {
        CryptCATAdminCalcHashFromFileHandle2(
            admin,
            locked.as_raw_handle(),
            &mut len,
            digest.as_mut_ptr(),
            0,
        )
    } == 0
        || len as usize != digest.len()
    {
        return Err(failed());
    }
    // SAFETY: lookup by this authenticated file's exact member digest.
    catalog.item =
        unsafe { CryptCATAdminEnumCatalogFromHash(admin, digest.as_ptr(), len, 0, null_mut()) };
    let mut info = CATALOG_INFO {
        cbStruct: size_of::<CATALOG_INFO>() as u32,
        ..Default::default()
    };
    // SAFETY: info is a fixed-size writable CATALOG_INFO structure.
    if catalog.item == 0
        || unsafe { CryptCATCatalogInfoFromContext(catalog.item, &mut info, 0) } == 0
        || info.wszCatalogFile[0] == 0
        || !info.wszCatalogFile.contains(&0)
    {
        return Err(failed());
    }
    let member: String = digest.iter().map(|b| format!("{b:02X}")).collect();
    let tag: Vec<_> = member.encode_utf16().chain([0]).collect();
    let name: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut member = WINTRUST_CATALOG_INFO {
        cbStruct: size_of::<WINTRUST_CATALOG_INFO>() as u32,
        pcwszCatalogFilePath: info.wszCatalogFile.as_ptr(),
        pcwszMemberTag: tag.as_ptr(),
        pcwszMemberFilePath: name.as_ptr(),
        hMemberFile: locked.as_raw_handle(),
        pbCalculatedFileHash: digest.as_mut_ptr(),
        cbCalculatedFileHash: len,
        hCatAdmin: admin,
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        dwUnionChoice: WTD_CHOICE_CATALOG,
        Anonymous: WINTRUST_DATA_0 {
            pCatalog: &mut member,
        },
        dwStateAction: WTD_STATEACTION_IGNORE,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_DISABLE_MD2_MD4,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: all handles, the selected catalog, digest and NUL-terminated
    // fields stay valid for the complete synchronous trust evaluation.
    let status =
        unsafe { WinVerifyTrust(INVALID_HANDLE_VALUE, &mut action, (&raw mut data).cast()) };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status));
    }
    Ok(())
}
