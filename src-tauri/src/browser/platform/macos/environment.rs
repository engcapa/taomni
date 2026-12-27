//! macOS version/store/proxy capability probing and profile data clearing.
//!
//! Isolation: each profile uses its own `WKWebsiteDataStore`. On macOS 14+
//! that is the persistent identifier store derived from the profile's
//! `browser/sites/<profile-id>` identity; older systems get a dedicated
//! non-persistent store (never `defaultDataStore`) and report
//! `persistentSites=false`.
//!
//! Egress: only macOS 14+ exposes per-store `proxyConfigurations`, so older
//! systems advertise no routes and fail closed. On macOS 14+ explicit proxy
//! routes are applied to the store via Network.framework HTTP CONNECT/SOCKSv5
//! configurations; explicit direct mode is accepted only when the current
//! system proxy settings have no enabled HTTP/HTTPS/SOCKS/PAC proxy (the store
//! otherwise follows system settings). Credentialed upstreams stay inside the
//! leased local relay; only its disposable token enters Network.framework.

mod binding;
pub(super) use binding::{verify_navigation_binding, verify_view_binding};

use super::super::native_proxy::{self, Plan};
use super::super::site::{SitePaths, profile_id};
use super::state::{self, StoreInfo};
use super::{PlatformInner, RouteSnapshot, proxy_failed};
use crate::browser::model::{BrowserError, ErrorCode};
use crate::browser::network::ResolvedEgress;
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2::{ClassType, rc::Retained};
use objc2_foundation::{NSArray, NSDate, NSDefaultRunLoopMode, NSProcessInfo, NSRunLoop, NSUUID};
use objc2_web_kit::WKWebsiteDataStore;
use std::ffi::{CString, c_char, c_void};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use taomni_browser_routing::proxy_endpoint::ProxyKind;
use zeroize::Zeroizing;

const CLEAR_TIMEOUT: Duration = Duration::from_secs(10);
const PROXY_ROUTES_MIN_MAJOR: i64 = 14;

#[link(name = "CFNetwork", kind = "framework")]
unsafe extern "C" {
    fn CFNetworkCopySystemProxySettings() -> *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFDictionaryGetValue(the_dict: *const c_void, key: *const c_void) -> *const c_void;
    fn CFStringCreateWithCString(
        alloc: *const c_void,
        c_str: *const c_char,
        encoding: u32,
    ) -> *const c_void;
    fn CFRelease(cf: *const c_void);
    fn CFGetTypeID(cf: *const c_void) -> usize;
    fn CFBooleanGetTypeID() -> usize;
    fn CFBooleanGetValue(boolean: *const c_void) -> u8;
    fn CFNumberGetTypeID() -> usize;
    fn CFNumberGetValue(number: *const c_void, the_type: i32, value_ptr: *mut c_void) -> u8;
}

/// `(major, minor, patch)` of the running macOS.
pub(super) fn os_version() -> (i64, i64, i64) {
    let info = NSProcessInfo::processInfo();
    let version = info.operatingSystemVersion();
    (
        version.majorVersion as i64,
        version.minorVersion as i64,
        version.patchVersion as i64,
    )
}

pub(super) fn engine_info() -> (String, bool, Option<&'static str>) {
    let (major, minor, patch) = os_version();
    (
        super::security::webkit_build()
            .unwrap_or_else(|| format!("WKWebView (macOS {major}.{minor}.{patch})")),
        true,
        None,
    )
}

/// Per-store proxy overrides (`WKWebsiteDataStore.proxyConfigurations`) exist
/// only on macOS 14+. Older systems keep WKWebView's system proxy settings and
/// therefore must not advertise or accept any route.
pub(super) fn routes_available() -> bool {
    os_version().0 >= PROXY_ROUTES_MIN_MAJOR
        && super::network_framework::get().is_some()
        && WKWebsiteDataStore::class()
            .instance_method(objc2::sel!(proxyConfigurations))
            .is_some()
        && WKWebsiteDataStore::class()
            .instance_method(objc2::sel!(setProxyConfigurations:))
            .is_some()
}

/// Persistence is a separate WebKit API, not a side effect of a usable proxy.
pub(super) fn persistent_stores_available() -> bool {
    os_version().0 >= PROXY_ROUTES_MIN_MAJOR
        && WKWebsiteDataStore::class()
            .class_method(objc2::sel!(dataStoreForIdentifier:))
            .is_some()
        && WKWebsiteDataStore::class()
            .class_method(objc2::sel!(removeDataStoreForIdentifier:completionHandler:))
            .is_some()
}

/// Old systems and direct mode with an active system proxy are not emulated.
pub(super) fn build_route(route: &ResolvedEgress) -> Result<Plan, BrowserError> {
    if !routes_available() {
        return Err(proxy_failed("proxy-routes-unavailable"));
    }
    if route.is_direct() && system_proxy_enabled() {
        return Err(proxy_failed("system-proxy-present"));
    }
    native_proxy::plan(route)
}

/// True when macOS system proxy settings enable HTTP, HTTPS, SOCKS or PAC.
pub(super) fn system_proxy_enabled() -> bool {
    unsafe {
        let settings = CFNetworkCopySystemProxySettings();
        if settings.is_null() {
            return true;
        }
        let keys = [
            "HTTPEnable",
            "HTTPSEnable",
            "SOCKSEnable",
            "ProxyAutoConfigEnable",
            "ProxyAutoDiscoveryEnable",
        ];
        let mut enabled = false;
        for key in keys {
            if cf_flag(settings, key) {
                enabled = true;
                break;
            }
        }
        CFRelease(settings);
        enabled
    }
}

unsafe fn cf_flag(dict: *const c_void, key: &str) -> bool {
    let Ok(name) = CString::new(key) else {
        return false;
    };
    let cf_key = unsafe { CFStringCreateWithCString(std::ptr::null(), name.as_ptr(), 0x0800_0100) };
    if cf_key.is_null() {
        return false;
    }
    let value = unsafe { CFDictionaryGetValue(dict, cf_key) };
    let enabled = if value.is_null() {
        false
    } else {
        let type_id = unsafe { CFGetTypeID(value) };
        if type_id == unsafe { CFBooleanGetTypeID() } {
            unsafe { CFBooleanGetValue(value) != 0 }
        } else if type_id == unsafe { CFNumberGetTypeID() } {
            let mut number: i32 = 0;
            let ok = unsafe {
                CFNumberGetValue(
                    value,
                    9, // kCFNumberIntType
                    (&mut number as *mut i32).cast::<c_void>(),
                )
            };
            ok != 0 && number != 0
        } else {
            false
        }
    };
    unsafe { CFRelease(cf_key) };
    enabled
}

/// Deterministic 16-byte UUID derived from the profile's isolated site identity
/// (the 16-hex-character root directory id, repeated). Never derived from a
/// URL or user input.
pub(super) fn profile_identifier(inner: &PlatformInner) -> [u8; 16] {
    identifier_from_profile_id(&profile_id(
        inner
            .paths
            .browser_partition
            .as_deref()
            .unwrap_or(&inner.paths.data),
    ))
}

pub(super) fn identifier_from_profile_id(id: &str) -> [u8; 16] {
    let mut half = [0u8; 8];
    let bytes = id.as_bytes();
    for (index, slot) in half.iter_mut().enumerate() {
        let hi = bytes
            .get(index * 2)
            .and_then(|byte| hex_nibble(*byte))
            .unwrap_or(0);
        let lo = bytes
            .get(index * 2 + 1)
            .and_then(|byte| hex_nibble(*byte))
            .unwrap_or(0);
        *slot = (hi << 4) | lo;
    }
    let mut out = [0u8; 16];
    out[..8].copy_from_slice(&half);
    out[8..].copy_from_slice(&half);
    out
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Configure the profile store before admitting a page. Network.framework objects
/// returned by the create rules have +1 ownership and are released on every exit.
fn apply_proxy_to_store(
    store: &WKWebsiteDataStore,
    route: &RouteSnapshot,
) -> Result<Option<Retained<NSObject>>, BrowserError> {
    if !store.respondsToSelector(objc2::sel!(proxyConfigurations))
        || !store.respondsToSelector(objc2::sel!(setProxyConfigurations:))
    {
        return Err(proxy_failed("proxy-routes-unavailable"));
    }
    let proxies: Retained<NSArray<NSObject>> = if let Some(proxy) = &route.proxy {
        let api = super::network_framework::get()
            .ok_or_else(|| proxy_failed("proxy-routes-unavailable"))?;
        let host = CString::new(proxy.host.as_str()).map_err(|_| proxy_failed("proxy-endpoint"))?;
        let port =
            CString::new(proxy.port.to_string()).map_err(|_| proxy_failed("proxy-endpoint"))?;
        unsafe {
            let endpoint: Retained<NSObject> =
                Retained::from_raw((api.endpoint)(host.as_ptr(), port.as_ptr()).cast())
                    .ok_or_else(|| proxy_failed("proxy-endpoint"))?;
            let endpoint_ptr = Retained::as_ptr(&endpoint).cast_mut().cast();
            let config: Retained<NSObject> = Retained::from_raw(
                match proxy.kind {
                    ProxyKind::Http => (api.http)(endpoint_ptr, std::ptr::null_mut()),
                    ProxyKind::Socks5 => (api.socks)(endpoint_ptr),
                }
                .cast(),
            )
            .ok_or_else(|| proxy_failed("proxy-endpoint"))?;
            let ptr = Retained::as_ptr(&config).cast_mut().cast();
            (api.failover)(ptr, false);
            if let Some(token) = &route.token {
                // Only generated ASCII relay tokens, never upstream user information.
                let terminated = |v: &str| {
                    let mut b = Zeroizing::new(Vec::with_capacity(v.len() + 1));
                    b.extend_from_slice(v.as_bytes());
                    b.push(0);
                    b
                };
                let user = terminated(&token.username);
                let pass = terminated(&token.password);
                (api.credentials)(ptr, user.as_ptr().cast(), pass.as_ptr().cast());
            }
            NSArray::arrayWithObject(&config)
        }
    } else {
        NSArray::array()
    };
    unsafe {
        let _: () = objc2::msg_send![store, setProxyConfigurations: &*proxies];
    }
    let expected = proxies.firstObject();
    binding::verify_proxy(store, expected.as_deref())?;
    Ok(expected)
}

/// Create (or reuse) the profile's isolated store, applying the active route.
pub(super) fn ensure_store(inner: &Arc<PlatformInner>) -> Result<StoreInfo, BrowserError> {
    let route = inner.route_snapshot()?;
    if let Some(info) = state::store_get(inner.id) {
        if info.route_key != route.installation {
            // Recheck on the AppKit queue: a new view may have arrived after Core's initial count.
            if !state::view_tabs(inner.id).is_empty() {
                return Err(proxy_failed("route-restart-required"));
            }
            invalidate_download_bindings(inner);
            let installed = apply_proxy_to_store(&info.store, &route)?;
            state::store_mark_proxy(inner.id, route.installation.clone(), installed);
        }
        return state::store_get(inner.id).ok_or_else(|| proxy_failed("store"));
    }
    let mtm = objc2_foundation::MainThreadMarker::new()
        .ok_or_else(|| BrowserError::unavailable("main-thread"))?;
    let (major, _, _) = os_version();
    let identifier = profile_identifier(inner);
    let persistent = major >= PROXY_ROUTES_MIN_MAJOR && !inner.paths.private_browser();
    if persistent && !persistent_stores_available() {
        return Err(BrowserError::unavailable("persistent-store-unavailable"));
    }
    let store = if persistent {
        let uuid = NSUUID::from_bytes(identifier);
        unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&uuid, mtm) }
    } else {
        // Routed views are refused on old macOS; this path only exists for
        // completeness/clear-site-data bookkeeping.
        unsafe { WKWebsiteDataStore::nonPersistentDataStore(mtm) }
    };
    let proxy_object = apply_proxy_to_store(&store, &route)?;
    let info = StoreInfo {
        store,
        proxy_object,
        persistent,
        identifier: persistent.then_some(identifier),
        route_key: route.installation,
    };
    state::store_set(inner.id, info.clone());
    Ok(info)
}

/// Re-apply a route to an existing store (called on the main thread by
/// `set_proxy` when a store already exists).
pub(super) fn apply_store_route(
    inner: &Arc<PlatformInner>,
    route: &RouteSnapshot,
) -> Result<(), BrowserError> {
    if let Some(info) = state::store_get(inner.id) {
        if info.route_key != route.installation {
            // Recheck on the AppKit queue: a new view may have arrived after Core's initial count.
            if !state::view_tabs(inner.id).is_empty() {
                return Err(proxy_failed("route-restart-required"));
            }
            invalidate_download_bindings(inner);
        }
        let installed = apply_proxy_to_store(&info.store, route)?;
        state::store_mark_proxy(inner.id, route.installation.clone(), installed);
    }
    Ok(())
}

fn invalidate_download_bindings(inner: &Arc<PlatformInner>) {
    for tab in state::view_tabs(inner.id) {
        state::with_view(inner.id, &tab, |entry| {
            entry.runtime.document_guard.invalidate_download()
        });
    }
}

/// Pump the main run loop until `done` or timeout. Blocks are delivered on the
/// main queue; this keeps `clear_site_data` synchronous for Core.
fn runloop_wait(done: &AtomicBool, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while !done.load(Ordering::SeqCst) && Instant::now() < deadline {
        unsafe {
            let limit = NSDate::dateWithTimeIntervalSinceNow(0.02);
            let _ = NSRunLoop::currentRunLoop().runMode_beforeDate(NSDefaultRunLoopMode, &limit);
        }
    }
}

/// Clear the profile's website data. With live views the store's data types
/// are removed in place; when no view remains the store is removed from the
/// registry and, on macOS 14+, the OS identifier store is deleted. Must run on
/// the main thread.
pub(super) fn clear_site_data(inner: &Arc<PlatformInner>) -> Result<(), BrowserError> {
    let live = !state::view_tabs(inner.id).is_empty();
    let existing = state::store_get(inner.id);
    let mtm = objc2_foundation::MainThreadMarker::new()
        .ok_or_else(|| BrowserError::unavailable("main-thread"))?;
    let (major, _, _) = os_version();
    let identified = major >= PROXY_ROUTES_MIN_MAJOR && !inner.paths.private_browser();
    if identified && !persistent_stores_available() {
        return Err(BrowserError::unavailable("persistent-store-unavailable"));
    }
    let store = if let Some(info) = &existing {
        Some(info.store.clone())
    } else if identified {
        let uuid = NSUUID::from_bytes(profile_identifier(inner));
        Some(unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&uuid, mtm) })
    } else {
        None
    };
    drop(existing);
    if let Some(store) = store {
        let done = Arc::new(AtomicBool::new(false));
        let done_c = done.clone();
        let block = block2::RcBlock::new(move || {
            done_c.store(true, Ordering::SeqCst);
        });
        unsafe {
            let types = WKWebsiteDataStore::allWebsiteDataTypes(mtm);
            store.removeDataOfTypes_modifiedSince_completionHandler(
                &types,
                &NSDate::distantPast(),
                &block,
            );
        }
        runloop_wait(&done, CLEAR_TIMEOUT);
        if !done.load(Ordering::SeqCst) {
            return Err(BrowserError::storage("site-clear"));
        }
        if live {
            return Ok(());
        }
        let _ = state::store_remove(inner.id);
    }
    if identified {
        let identifier = profile_identifier(inner);
        let uuid = NSUUID::from_bytes(identifier);
        let done = Arc::new(AtomicBool::new(false));
        let failed = Arc::new(AtomicBool::new(false));
        let done_c = done.clone();
        let failed_c = failed.clone();
        let block = block2::RcBlock::new(move |error: *mut objc2_foundation::NSError| {
            if !error.is_null() {
                failed_c.store(true, Ordering::SeqCst);
            }
            done_c.store(true, Ordering::SeqCst);
        });
        unsafe {
            WKWebsiteDataStore::removeDataStoreForIdentifier_completionHandler(&uuid, &block, mtm);
        }
        runloop_wait(&done, CLEAR_TIMEOUT);
        if !done.load(Ordering::SeqCst) || failed.load(Ordering::SeqCst) {
            return Err(BrowserError::storage("site-clear"));
        }
    }
    // Persistent identifier stores are managed by WebKit outside the app-data
    // tree; only an app-owned stale site directory needs cleanup (none is
    // created by this adapter beyond the shared profile identity).
    let _ = SitePaths::for_profile(&inner.paths);
    Ok(())
}

pub(super) fn storage_error(detail: &str) -> BrowserError {
    BrowserError::new(ErrorCode::StorageFailed, true).detail(detail)
}
