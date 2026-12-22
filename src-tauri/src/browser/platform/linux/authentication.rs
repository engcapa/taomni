//! Authorize only the ephemeral local forwarder for the active native view.
use super::super::proxy::AUTH_REALM;
use super::PlatformInner;
use super::state::emit_view_event;
use crate::browser::driver::DriverEvent;
use gtk::prelude::*;
use std::sync::Arc;
use webkit2gtk::AuthenticationRequestExt;

/// The forwarder's 407 challenge uses [`AUTH_REALM`] and is answered with the
/// in-memory loopback token so the native page never sees a credential dialog
/// and other local processes cannot use the forwarder. All other HTTP
/// authentication (site Basic auth, upstream proxy 407) is cancelled and
/// reported as a denied permission; no native credential dialog is ever shown.
pub(super) fn handle_authenticate(
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    owner: &str,
    binding: Option<&crate::browser::download::origin::NativeDownloadBinding>,
    view_epoch: u64,
    request: &webkit2gtk::AuthenticationRequest,
) -> bool {
    if request.is_for_proxy() {
        let realm = request
            .realm()
            .map(|realm| realm.to_string())
            .unwrap_or_default();
        if realm == AUTH_REALM
            && !request.is_retry()
            && request.scheme() == webkit2gtk::AuthenticationScheme::HttpBasic
        {
            if let Some(token) = binding.and_then(|binding| {
                inner.proxy_token_for(
                    tab_id,
                    owner,
                    binding,
                    request.host().as_deref(),
                    request.port(),
                )
            }) {
                let credential = webkit2gtk::Credential::new(
                    &token.username,
                    &token.password,
                    webkit2gtk::CredentialPersistence::None,
                );
                // The safe binding lacks `authenticate`; call the C API used by
                // the documented WebKitGTK proxy-auth flow.
                unsafe {
                    webkit2gtk::ffi::webkit_authentication_request_authenticate(
                        request.as_ptr() as *mut _,
                        credential.as_ptr(),
                    );
                }
                return true;
            }
        }
        request.cancel();
        emit_view_event(
            inner,
            view_epoch,
            DriverEvent::PermissionDenied {
                tab_id: tab_id.to_string(),
                kind: "proxy-authentication".into(),
            },
        );
        return true;
    }
    request.cancel();
    emit_view_event(
        inner,
        view_epoch,
        DriverEvent::PermissionDenied {
            tab_id: tab_id.to_string(),
            kind: "authentication".into(),
        },
    );
    true
}
