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
//! otherwise follows system settings). Credentialed upstream proxies are
//! rejected fail-closed because the per-store API has no authentication hook.

use super::super::site::{SitePaths, profile_id};
use super::state::{self, StoreInfo};
use super::{PlatformInner, proxy_failed};
use crate::browser::model::{BrowserError, ErrorCode};
use crate::browser::network::ResolvedEgress;
use crate::proxy::ResolvedProxy;
use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2_foundation::{
    NSArray, NSDate, NSDefaultRunLoopMode, NSObjectNSKeyValueCoding, NSProcessInfo, NSRunLoop,
    NSUUID, ns_string,
};
use objc2_web_kit::WKWebsiteDataStore;
use std::ffi::{CString, c_char, c_void};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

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

#[link(name = "Network", kind = "framework")]
unsafe extern "C" {
    fn nw_endpoint_create_host(host: *const c_char, port: *const c_char) -> *mut c_void;
    fn nw_proxy_config_create_http_connect(
        endpoint: *mut c_void,
        tls_options: *mut c_void,
    ) -> *mut c_void;
    fn nw_proxy_config_create_socksv5(endpoint: *mut c_void) -> *mut c_void;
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
pub(super) fn routes_available_major() -> i64 {
    PROXY_ROUTES_MIN_MAJOR
}

pub(super) fn routes_available() -> bool {
    os_version().0 >= PROXY_ROUTES_MIN_MAJOR
}

/// A validated route for the macOS engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RouteSpec {
    pub key: String,
    pub proxy_url: Option<String>,
}

impl RouteSpec {
    pub fn is_proxy(&self) -> bool {
        self.proxy_url.is_some()
    }
}

/// Build and validate a route. Fails closed on old macOS, credentialed
/// proxies and direct mode while a system proxy is active.
pub(super) fn build_route(route: &ResolvedEgress) -> Result<RouteSpec, BrowserError> {
    if !routes_available() {
        return Err(proxy_failed("proxy-routes-unavailable"));
    }
    let scope = if route.is_direct() { "direct" } else { "proxy" };
    let key = format!("{scope}:{}", route.version);
    if route.is_direct() {
        if system_proxy_enabled() {
            return Err(proxy_failed("system-proxy-present"));
        }
        return Ok(RouteSpec {
            key,
            proxy_url: None,
        });
    }
    let proxy = route
        .proxy
        .as_ref()
        .ok_or_else(|| proxy_failed("proxy-route"))?;
    if !proxy.username.is_empty() || !proxy.password.is_empty() {
        return Err(proxy_failed("proxy-auth"));
    }
    let host = proxy.host.trim().to_string();
    let port = proxy.port;
    if host.is_empty()
        || port == 0
        || host
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control() || ch == '/' || ch == '@')
    {
        return Err(proxy_failed("proxy-endpoint"));
    }
    let scheme = match proxy.kind.as_str() {
        "http" => "http",
        "socks5" => "socks5",
        _ => return Err(proxy_failed("proxy-kind")),
    };
    Ok(RouteSpec {
        key,
        proxy_url: Some(format!("{scheme}://{host}:{port}")),
    })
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

fn parse_proxy_url(proxy_url: &str) -> Result<(String, String, String), BrowserError> {
    let parsed = url::Url::parse(proxy_url).map_err(|_| proxy_failed("proxy-endpoint"))?;
    let scheme = match parsed.scheme() {
        "http" => "http",
        "socks5" => "socks5",
        _ => return Err(proxy_failed("proxy-kind")),
    };
    let host = parsed
        .host_str()
        .ok_or_else(|| proxy_failed("proxy-endpoint"))?
        .to_string();
    let port = parsed
        .port()
        .ok_or_else(|| proxy_failed("proxy-endpoint"))?
        .to_string();
    Ok((scheme.to_string(), host, port))
}

/// Apply the explicit route to a store's `proxyConfigurations` (macOS 14+).
/// `None` sets the empty override array, which is only accepted after the
/// caller verified no system proxy is enabled.
pub(super) fn apply_proxy_to_store(
    store: &WKWebsiteDataStore,
    proxy_url: Option<&str>,
) -> Result<(), BrowserError> {
    if let Some(proxy_url) = proxy_url {
        let (scheme, host, port) = parse_proxy_url(proxy_url)?;
        let host_c = CString::new(host).map_err(|_| proxy_failed("proxy-endpoint"))?;
        let port_c = CString::new(port).map_err(|_| proxy_failed("proxy-endpoint"))?;
        unsafe {
            let endpoint = nw_endpoint_create_host(host_c.as_ptr(), port_c.as_ptr());
            if endpoint.is_null() {
                return Err(proxy_failed("proxy-endpoint"));
            }
            let config = if scheme == "socks5" {
                nw_proxy_config_create_socksv5(endpoint)
            } else {
                nw_proxy_config_create_http_connect(endpoint, std::ptr::null_mut())
            };
            if config.is_null() {
                return Err(proxy_failed("proxy-endpoint"));
            }
            let object: &NSObject = &*(config as *const NSObject);
            let proxies: Retained<NSArray<NSObject>> = NSArray::arrayWithObject(object);
            store.setValue_forKey(Some(&proxies), ns_string!("proxyConfigurations"));
        }
    } else {
        let empty: Retained<NSArray<NSObject>> = NSArray::array();
        unsafe {
            store.setValue_forKey(Some(&empty), ns_string!("proxyConfigurations"));
        }
    }
    Ok(())
}

/// Create (or reuse) the profile's isolated store, applying the active route.
pub(super) fn ensure_store(inner: &Arc<PlatformInner>) -> Result<StoreInfo, BrowserError> {
    let route = inner.route_snapshot()?;
    if let Some(info) = state::store_get(inner.id) {
        if info.route_key != route.key {
            invalidate_download_bindings(inner);
            apply_proxy_to_store(&info.store, route.proxy_url.as_deref())?;
            state::store_mark_proxy(inner.id, route.proxy_url.clone(), route.key.clone());
        }
        return state::store_get(inner.id).ok_or_else(|| proxy_failed("store"));
    }
    let mtm = objc2_foundation::MainThreadMarker::new()
        .ok_or_else(|| BrowserError::unavailable("main-thread"))?;
    let (major, _, _) = os_version();
    let identifier = profile_identifier(inner);
    let persistent = major >= PROXY_ROUTES_MIN_MAJOR && !inner.paths.private_browser();
    let store = if persistent {
        let uuid = NSUUID::from_bytes(identifier);
        unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&uuid, mtm) }
    } else {
        // Routed views are refused on old macOS; this path only exists for
        // completeness/clear-site-data bookkeeping.
        unsafe { WKWebsiteDataStore::nonPersistentDataStore(mtm) }
    };
    apply_proxy_to_store(&store, route.proxy_url.as_deref())?;
    let info = StoreInfo {
        store,
        persistent,
        identifier: persistent.then_some(identifier),
        proxy_applied: route.proxy_url,
        route_key: route.key,
    };
    state::store_set(inner.id, info.clone());
    Ok(info)
}

/// Re-apply a route to an existing store (called on the main thread by
/// `set_proxy` when a store already exists).
pub(super) fn apply_store_route(
    inner: &Arc<PlatformInner>,
    proxy_url: Option<&str>,
    route_key: String,
) -> Result<(), BrowserError> {
    if let Some(info) = state::store_get(inner.id) {
        if info.route_key != route_key {
            invalidate_download_bindings(inner);
        }
        apply_proxy_to_store(&info.store, proxy_url)?;
        state::store_mark_proxy(inner.id, proxy_url.map(str::to_string), route_key);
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
