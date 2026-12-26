use super::*;
use crate::browser::site::CertificateFacts;
use gtk::glib::prelude::ObjectExt;
impl PlatformDriver {
    pub(crate) fn certificate_facts(
        &self,
        tab: &str,
        epoch: u64,
        url: &str,
    ) -> Option<CertificateFacts> {
        let app = self.app().ok()?;
        let inner = self.inner.clone();
        let tab = tab.to_owned();
        let url = url.to_owned();
        run_on_main(&app, move || {
            state::with_state(inner.id, |s| {
                let e = s.views.get(&tab)?;
                if state::live_document_epoch(&e.runtime, &e.retired) != Some(epoch)
                    || e.view.uri().as_deref() != Some(url.as_str())
                {
                    return None;
                }
                let (cert, flags) = e.view.tls_info()?;
                Some(certificate_names(
                    &cert,
                    if flags.is_empty() {
                        "verified"
                    } else {
                        "rejected"
                    },
                ))
            })
        })
        .ok()
        .flatten()
    }
}
pub(super) fn certificate_names(
    cert: &gtk::gio::TlsCertificate,
    status: &'static str,
) -> CertificateFacts {
    let name = |key: &str| {
        cert.find_property(key)
            .and_then(|_| cert.property::<Option<String>>(key))
    };
    CertificateFacts::new(status, name("subject-name"), name("issuer-name"))
}
pub(super) fn failure_detail(f: gtk::gio::TlsCertificateFlags) -> &'static str {
    use gtk::gio::TlsCertificateFlags as F;
    for (flag, tag) in [
        (F::REVOKED, "cert-revoked"),
        (F::BAD_IDENTITY, "cert-hostname"),
        (F::EXPIRED, "cert-expired"),
        (F::NOT_ACTIVATED, "cert-not-yet-valid"),
        (F::UNKNOWN_CA, "cert-untrusted"),
        (F::INSECURE, "cert-insecure"),
    ] {
        if f.contains(flag) {
            return tag;
        }
    }
    "certificate"
}
