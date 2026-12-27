//! Read already-established WK connection evidence. Never change trust results,
//! invoke a new trust evaluation or fetch certificates over the network.
use super::*;
use crate::browser::site::CertificateFacts;
use core_foundation::{
    base::TCFType,
    string::{CFString, CFStringRef},
};
use std::ffi::c_void;
#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn SecTrustGetCertificateCount(trust: *const c_void) -> isize;
    fn SecTrustGetCertificateAtIndex(trust: *const c_void, index: isize) -> *const c_void;
    fn SecCertificateCopySubjectSummary(certificate: *const c_void) -> CFStringRef;
}
impl PlatformDriver {
    pub(crate) fn certificate_facts(
        &self,
        tab: &str,
        epoch: u64,
        url: &str,
    ) -> Option<CertificateFacts> {
        let app = self.attached_app().ok()?;
        let id = self.inner.id;
        let tab = tab.to_owned();
        let url = url.to_owned();
        dispatch_main(&app, move || {
            Ok(state::with_view(id, &tab, |v| {
                if v.runtime.crashed
                    || v.runtime.document_guard.quarantined()
                    || v.runtime.view_epoch != epoch
                    || delegates::webview_url(&v.webview) != url
                {
                    return None;
                }
                // SAFETY: WKWebView owns the borrowed trust object for this main-thread
                // callback. Only inspect certificates in the established chain.
                let trust: *const c_void = unsafe { objc2::msg_send![&*v.webview, serverTrust] };
                if trust.is_null() {
                    return None;
                }
                let count = unsafe { SecTrustGetCertificateCount(trust) };
                let name = |index: isize| {
                    if index >= count {
                        return None;
                    }
                    let cert = unsafe { SecTrustGetCertificateAtIndex(trust, index) };
                    if cert.is_null() {
                        return None;
                    }
                    let label = unsafe { SecCertificateCopySubjectSummary(cert) };
                    if label.is_null() {
                        None
                    } else {
                        Some(unsafe { CFString::wrap_under_create_rule(label) }.to_string())
                    }
                };
                let secure: objc2::runtime::Bool =
                    unsafe { objc2::msg_send![&*v.webview, hasOnlySecureContent] };
                Some(CertificateFacts::new(
                    if secure.as_bool() {
                        "verified"
                    } else {
                        "mixed"
                    },
                    name(0),
                    name(1),
                ))
            })
            .flatten())
        })
        .ok()
        .flatten()
    }
}
