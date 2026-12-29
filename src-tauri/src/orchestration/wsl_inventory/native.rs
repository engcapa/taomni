//! Current-user Win32 metadata only. Read the fixed DistributionName value
//! and confirm every candidate through WSL's registration API. Never read
//! BasePath, environment, account IDs or launch a shell or distribution.
use super::{
    Result,
    names::{self, Index},
    unavailable,
};
use std::ffi::c_void;
use windows::{
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    },
    core::{s, w},
};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE, KEY_WOW64_64KEY, REG_SZ},
};

const CATALOG: &str = r"Software\Microsoft\Windows\CurrentVersion\Lxss";

#[link(name = "advapi32")]
unsafe extern "system" {
    #[link_name = "RegQueryValueExW"]
    fn query_name(
        key: *mut c_void,
        name: *const u16,
        reserved: *mut u32,
        kind: *mut u32,
        value: *mut u8,
        length: *mut u32,
    ) -> i32;
}

fn root() -> Result<RegKey> {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(
            CATALOG,
            KEY_ENUMERATE_SUB_KEYS | KEY_QUERY_VALUE | KEY_WOW64_64KEY,
        )
        .map_err(|_| unavailable())
}

fn name(entry: &RegKey) -> Result<String> {
    let mut bytes = [0u8; names::MAX_BYTES];
    let mut length = bytes.len() as u32;
    let mut kind = 0;
    // Use a fixed buffer even if an entry changes during the query. Never
    // allocate based on an untrusted registry value's size.
    let status = unsafe {
        query_name(
            entry.raw_handle() as _,
            w!("DistributionName").as_ptr(),
            std::ptr::null_mut(),
            &mut kind,
            bytes.as_mut_ptr(),
            &mut length,
        )
    };
    if status != 0 || kind != REG_SZ as u32 {
        return Err(unavailable());
    }
    names::decode(bytes.get(..length as usize).ok_or_else(unavailable)?)
}

fn revision(key: &RegKey) -> Result<(u64, u32)> {
    let info = key.query_info().map_err(|_| unavailable())?;
    let time = info.last_write_time;
    Ok((
        (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime),
        info.sub_keys,
    ))
}

fn observe(check: &dyn Fn() -> Result<()>) -> Result<Index> {
    let catalog = root()?;
    let version = revision(&catalog)?;
    if version.1 > names::MAX {
        return Err(unavailable());
    }
    let mut result = Index {
        revision: version.0,
        ..Index::default()
    };
    for raw in catalog.enum_keys().take(names::MAX as usize + 1) {
        check()?;
        let raw = raw.map_err(|_| unavailable())?;
        let id = names::key(&raw)?;
        let entry = catalog
            .open_subkey_with_flags(raw, KEY_QUERY_VALUE | KEY_WOW64_64KEY)
            .map_err(|_| unavailable())?;
        let before = revision(&entry)?;
        let label = name(&entry)?;
        if revision(&entry)? != before || result.entries.insert(id, (before.0, label)).is_some() {
            return Err(unavailable());
        }
    }
    if result.entries.len() != version.1 as usize || revision(&catalog)? != version {
        return Err(unavailable());
    }
    Ok(result)
}

// Resolve the optional system contract at runtime. Machines without WSL
// must still be able to launch Core. Keep the library alive across calls.
struct Module(HMODULE);
impl Drop for Module {
    fn drop(&mut self) {
        let _ = unsafe { FreeLibrary(self.0) };
    }
}
type CheckRegistration = unsafe extern "system" fn(*const u16) -> i32;
struct Api {
    _library: Module,
    registered: CheckRegistration,
}
impl Api {
    fn load() -> Result<Self> {
        let library = Module(
            unsafe {
                LoadLibraryExW(
                    w!("api-ms-win-wsl-api-l1-1-0.dll"),
                    None,
                    LOAD_LIBRARY_SEARCH_SYSTEM32,
                )
            }
            .map_err(|_| unavailable())?,
        );
        let symbol = unsafe { GetProcAddress(library.0, s!("WslIsDistributionRegistered")) }
            .ok_or_else(unavailable)?;
        // wslapi.h declares BOOL WINAPI WslIsDistributionRegistered(PCWSTR).
        let registered: CheckRegistration = unsafe { std::mem::transmute(symbol) };
        Ok(Self {
            _library: library,
            registered,
        })
    }
    fn contains(&self, name: &str) -> bool {
        let text = name.encode_utf16().chain([0]).collect::<Vec<_>>();
        unsafe { (self.registered)(text.as_ptr()) != 0 }
    }
}

pub(super) fn available() -> bool {
    root().is_ok() && Api::load().is_ok()
}

pub(super) fn list(check: &dyn Fn() -> Result<()>) -> Result<Vec<String>> {
    let api = Api::load()?;
    names::collect(check, || observe(check), |name| Ok(api.contains(name)))
}
