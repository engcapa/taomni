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
                // The optional GLib 2.70 properties may not exist on an older
                // supported runtime. Never project PEM, serial numbers or keys.
                let name = |key: &str| {
                    cert.find_property(key)
                        .and_then(|_| cert.property::<Option<String>>(key))
                };
                Some(CertificateFacts::new(
                    if flags.is_empty() {
                        "verified"
                    } else {
                        "rejected"
                    },
                    name("subject-name"),
                    name("issuer-name"),
                ))
            })
        })
        .ok()
        .flatten()
    }
}
