//! Modern proxy functions must not become strong launch dependencies on the
//! older macOS versions that can still run the app. Load only Apple's absolute
//! system framework, and install no partial table.
use std::ffi::{CStr, c_char, c_void};
type Object = *mut c_void;
type Endpoint = unsafe extern "C" fn(*const c_char, *const c_char) -> Object;
type Http = unsafe extern "C" fn(Object, Object) -> Object;
type Socks = unsafe extern "C" fn(Object) -> Object;
type Credentials = unsafe extern "C" fn(Object, *const c_char, *const c_char);
type Failover = unsafe extern "C" fn(Object, bool);

pub(super) struct Api {
    pub endpoint: Endpoint,
    pub http: Http,
    pub socks: Socks,
    pub credentials: Credentials,
    pub failover: Failover,
}

// SAFETY: lookup must return the system symbol of exactly the declared native
// ABI or null, and successful tables must not outlive the framework handle.
unsafe fn resolve(mut lookup: impl FnMut(&CStr) -> Object) -> Option<Api> {
    macro_rules! need {
        ($symbol:expr,$ty:ty) => {{
            let ptr = lookup($symbol);
            if ptr.is_null() {
                return None;
            }
            unsafe { std::mem::transmute::<Object, $ty>(ptr) }
        }};
    }
    Some(Api {
        endpoint: need!(c"nw_endpoint_create_host", Endpoint),
        http: need!(c"nw_proxy_config_create_http_connect", Http),
        socks: need!(c"nw_proxy_config_create_socksv5", Socks),
        credentials: need!(c"nw_proxy_config_set_username_and_password", Credentials),
        failover: need!(c"nw_proxy_config_set_failover_allowed", Failover),
    })
}

#[cfg(target_os = "macos")]
pub(super) fn get() -> Option<&'static Api> {
    use std::sync::OnceLock;
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let handle = libc::dlopen(
            c"/System/Library/Frameworks/Network.framework/Network".as_ptr(),
            libc::RTLD_LAZY | libc::RTLD_LOCAL,
        );
        if handle.is_null() {
            return None;
        }
        let api = resolve(|name| libc::dlsym(handle, name.as_ptr()));
        if api.is_none() {
            libc::dlclose(handle);
        }
        // One successful reference lives exactly as long as this process-wide
        // table. Endpoint/configuration objects are separately RAII-managed.
        api
    })
    .as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;
    unsafe extern "C" fn endpoint(_: *const c_char, _: *const c_char) -> Object {
        std::ptr::null_mut()
    }
    unsafe extern "C" fn http(_: Object, _: Object) -> Object {
        std::ptr::null_mut()
    }
    unsafe extern "C" fn socks(_: Object) -> Object {
        std::ptr::null_mut()
    }
    unsafe extern "C" fn credentials(_: Object, _: *const c_char, _: *const c_char) {}
    unsafe extern "C" fn failover(_: Object, _: bool) {}
    #[test]
    fn only_a_complete_system_api_can_enable_the_route() {
        let syms = [
            (c"nw_endpoint_create_host", endpoint as *const () as Object),
            (
                c"nw_proxy_config_create_http_connect",
                http as *const () as Object,
            ),
            (
                c"nw_proxy_config_create_socksv5",
                socks as *const () as Object,
            ),
            (
                c"nw_proxy_config_set_username_and_password",
                credentials as *const () as Object,
            ),
            (
                c"nw_proxy_config_set_failover_allowed",
                failover as *const () as Object,
            ),
        ];
        for missing in 0..=syms.len() {
            let api = unsafe {
                resolve(|name| {
                    syms.iter()
                        .enumerate()
                        .find(|(i, (key, _))| *i != missing && *key == name)
                        .map(|(_, (_, value))| *value)
                        .unwrap_or(std::ptr::null_mut())
                })
            };
            assert_eq!(api.is_some(), missing == syms.len());
        }
    }
}
