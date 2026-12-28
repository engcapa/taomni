//! Security.framework checks run offline. A sandbox flag on an unsigned
//! executable or matching identifier alone must never admit the helper.
use super::{Result, require};
use core_foundation::{base::TCFType, string::CFString, url::CFURL};
use core_foundation_sys::{
    array::{CFArrayGetCount, CFArrayGetTypeID, CFArrayGetValueAtIndex},
    base::{CFEqual, CFGetTypeID, CFRelease, CFTypeRef},
    dictionary::{
        CFDictionaryGetCount, CFDictionaryGetTypeID, CFDictionaryGetValue, CFDictionaryRef,
    },
    number::kCFBooleanTrue,
    string::CFStringRef,
};
use security_framework_sys::code_signing::*;
use std::{
    path::Path,
    ptr::{null, null_mut},
};

const IDENTIFIER: &str = "com.taomni.app.agent-check";
const SANDBOX: &str = "com.apple.security.app-sandbox";
const SIGNING_INFO: SecCSFlags = 1 << 1;

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecCodeInfoCertificates: CFStringRef;
    static kSecCodeInfoEntitlementsDict: CFStringRef;
    static kSecCodeInfoIdentifier: CFStringRef;
    fn SecCodeCopyStaticCode(
        code: SecCodeRef,
        flags: SecCSFlags,
        out: *mut SecStaticCodeRef,
    ) -> i32;
    fn SecCodeCopySigningInformation(
        code: SecStaticCodeRef,
        flags: SecCSFlags,
        out: *mut CFDictionaryRef,
    ) -> i32;
    fn SecTaskCreateFromSelf(allocator: CFTypeRef) -> CFTypeRef;
    fn SecTaskCopyValueForEntitlement(
        task: CFTypeRef,
        entitlement: CFStringRef,
        error: *mut CFTypeRef,
    ) -> CFTypeRef;
}

// Every stored reference below follows the Create/Copy ownership rule.
struct Owned(CFTypeRef);
impl Owned {
    fn checked(value: CFTypeRef) -> Result<Self> {
        require(!value.is_null())?;
        Ok(Self(value))
    }
}
impl Drop for Owned {
    fn drop(&mut self) {
        unsafe {
            CFRelease(self.0);
        }
    }
}

fn own_code() -> Result<Owned> {
    let mut dynamic = null_mut();
    require(unsafe { SecCodeCopySelf(0, &mut dynamic) } == 0)?;
    let _dynamic = Owned::checked(dynamic.cast())?;
    let mut code = null_mut();
    require(unsafe { SecCodeCopyStaticCode(dynamic, 0, &mut code) } == 0)?;
    Owned::checked(code.cast())
}

fn static_code(path: &Path) -> Result<Owned> {
    let url = CFURL::from_path(path, false).ok_or(())?;
    let mut code = null_mut();
    require(unsafe { SecStaticCodeCreateWithPath(url.as_concrete_TypeRef(), 0, &mut code) } == 0)?;
    let result = Owned::checked(code.cast())?;
    let flags = kSecCSCheckAllArchitectures | kSecCSStrictValidate | kSecCSNoNetworkAccess;
    require(unsafe { SecStaticCodeCheckValidity(code, flags, null_mut()) } == 0)?;
    Ok(result)
}

struct Info(Owned);
impl Info {
    fn for_code(code: &Owned) -> Result<Self> {
        let mut result = null();
        require(
            unsafe {
                SecCodeCopySigningInformation(code.0.cast_mut().cast(), SIGNING_INFO, &mut result)
            } == 0,
        )?;
        Ok(Self(Owned::checked(result.cast())?))
    }
    fn field(&self, key: CFStringRef) -> Result<CFTypeRef> {
        let value = unsafe { CFDictionaryGetValue(self.0.0.cast(), key.cast()) };
        require(!value.is_null())?;
        Ok(value)
    }
    fn certificate(&self) -> Result<CFTypeRef> {
        let array = self.field(unsafe { kSecCodeInfoCertificates })?;
        require(unsafe {
            CFGetTypeID(array) == CFArrayGetTypeID() && CFArrayGetCount(array.cast()) > 0
        })?;
        let certificate = unsafe { CFArrayGetValueAtIndex(array.cast(), 0) };
        require(!certificate.is_null())?;
        Ok(certificate)
    }
    fn helper_only(&self) -> Result<()> {
        let id = self.field(unsafe { kSecCodeInfoIdentifier })?;
        require(unsafe { CFEqual(id, CFString::new(IDENTIFIER).as_CFTypeRef()) } != 0)?;
        let entitlements = self.field(unsafe { kSecCodeInfoEntitlementsDict })?;
        require(unsafe {
            CFGetTypeID(entitlements) == CFDictionaryGetTypeID()
                && CFDictionaryGetCount(entitlements.cast()) == 1
        })?;
        let flag = unsafe {
            CFDictionaryGetValue(entitlements.cast(), CFString::new(SANDBOX).as_CFTypeRef())
        };
        require(flag == unsafe { kCFBooleanTrue.cast() })
    }
}

pub(super) fn paired(binary: &Path) -> Result<()> {
    let host = Info::for_code(&own_code()?)?;
    let helper = Info::for_code(&static_code(binary)?)?;
    helper.helper_only()?;
    let first = host.certificate()?;
    let second = helper.certificate()?;
    require(unsafe { CFEqual(first, second) } != 0)
}

pub(super) fn active() -> Result<()> {
    let info = Info::for_code(&own_code()?)?;
    info.helper_only()?;
    info.certificate()?;
    let task = Owned::checked(unsafe { SecTaskCreateFromSelf(null()) })?;
    let key = CFString::new(SANDBOX);
    let flag = Owned::checked(unsafe {
        SecTaskCopyValueForEntitlement(task.0, key.as_concrete_TypeRef(), null_mut())
    })?;
    require(flag.0 == unsafe { kCFBooleanTrue.cast() })
}

// Bind a live, still-owned child to the CDHash of the pinned helper.
// Never release a provider program based solely on a path or a banner.
pub(super) fn running(pid: u32, path: &Path) -> Result<()> {
    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        static kSecCodeInfoUnique: CFStringRef;
    }
    let live = process(pid)?;
    live.helper_only()?;
    let expected = Info::for_code(&static_code(path)?)?;
    expected.helper_only()?;
    let host = Info::for_code(&own_code()?)?;
    let host_cert = host.certificate()?;
    let live_cert = live.certificate()?;
    let expected_cert = expected.certificate()?;
    let key = unsafe { kSecCodeInfoUnique };
    let observed = live.field(key)?;
    let original = expected.field(key)?;
    require(unsafe {
        CFEqual(host_cert, live_cert) != 0
            && CFEqual(live_cert, expected_cert) != 0
            && CFEqual(observed, original) != 0
    })
}

fn process(pid: u32) -> Result<Info> {
    use core_foundation::{dictionary::CFDictionary, number::CFNumber};
    let pid = i32::try_from(pid).map_err(|_| ())?;
    require(pid > 1)?;
    let key = unsafe { CFString::wrap_under_get_rule(kSecGuestAttributePid) };
    let attrs = CFDictionary::from_CFType_pairs(&[(key, CFNumber::from(pid))]);
    let mut dynamic = null_mut();
    require(
        unsafe {
            SecCodeCopyGuestWithAttributes(null_mut(), attrs.as_concrete_TypeRef(), 0, &mut dynamic)
        } == 0,
    )?;
    let _guest = Owned::checked(dynamic.cast())?;
    require(unsafe { SecCodeCheckValidity(dynamic, kSecCSNoNetworkAccess, null_mut()) } == 0)?;
    let mut raw = null_mut();
    require(unsafe { SecCodeCopyStaticCode(dynamic, 0, &mut raw) } == 0)?;
    Info::for_code(&Owned::checked(raw.cast())?)
}

#[cfg(feature = "mac-helper")]
pub(super) fn desktop_parent() -> Result<()> {
    let pid = unsafe { libc::getppid() };
    require(pid > 1)?;
    let parent = process(pid as u32)?;
    let own = Info::for_code(&own_code()?)?;
    let own_key = own.certificate()?;
    let parent_key = parent.certificate()?;
    let id = parent.field(unsafe { kSecCodeInfoIdentifier })?;
    require(
        unsafe { CFEqual(own_key, parent_key) != 0 }
            && ["com.taomni.app", "com.taomni.app.qa"]
                .iter()
                .any(|name| unsafe { CFEqual(id, CFString::new(name).as_CFTypeRef()) != 0 })
            && unsafe { libc::getppid() } == pid,
    )
}
