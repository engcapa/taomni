//! Prefer the native GError domain/code. Messages are a last resort for
//! WebKit/Network errors that discard the underlying GIO classification.
use super::{LoadFailureKind, gio, glib};

pub(super) fn classify(error: &glib::Error) -> LoadFailureKind {
    if error.is::<gio::TlsError>() {
        return LoadFailureKind::Tls;
    }
    match error.kind::<gio::IOErrorEnum>() {
        Some(gio::IOErrorEnum::Cancelled) => return LoadFailureKind::Cancelled,
        Some(gio::IOErrorEnum::TimedOut) => return LoadFailureKind::Timeout,
        Some(
            gio::IOErrorEnum::ProxyFailed
            | gio::IOErrorEnum::ProxyAuthFailed
            | gio::IOErrorEnum::ProxyNeedAuth
            | gio::IOErrorEnum::ProxyNotAllowed,
        ) => return LoadFailureKind::Proxy,
        _ => {}
    }
    let message = error.message().to_ascii_lowercase();
    // A certificate/handshake failure on a proxy is still a TLS failure.
    if ["tls", "certificate", "ssl", "handshake"]
        .iter()
        .any(|part| message.contains(part))
    {
        LoadFailureKind::Tls
    } else if message.contains("timed out") || message.contains("timeout") {
        LoadFailureKind::Timeout
    } else if message.contains("proxy") {
        LoadFailureKind::Proxy
    } else {
        LoadFailureKind::Network
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_domains_do_not_depend_on_english_error_text() {
        for (code, expected) in [
            (gio::IOErrorEnum::ProxyAuthFailed, LoadFailureKind::Proxy),
            (gio::IOErrorEnum::ProxyFailed, LoadFailureKind::Proxy),
            (gio::IOErrorEnum::ProxyNeedAuth, LoadFailureKind::Proxy),
            (gio::IOErrorEnum::ProxyNotAllowed, LoadFailureKind::Proxy),
            (gio::IOErrorEnum::TimedOut, LoadFailureKind::Timeout),
            (gio::IOErrorEnum::Cancelled, LoadFailureKind::Cancelled),
        ] {
            let error = glib::Error::new(code, "连接终止");
            assert_eq!(classify(&error), expected);
        }
        assert_eq!(
            classify(&glib::Error::new(gio::TlsError::BadCertificate, "proxy")),
            LoadFailureKind::Tls
        );
    }

    #[test]
    fn uncertain_transport_never_reclassifies_a_certificate_as_a_proxy_error() {
        for (text, expected) in [
            (
                "proxy certificate verification failed",
                LoadFailureKind::Tls,
            ),
            ("SSL handshake timeout", LoadFailureKind::Tls),
            ("timeout", LoadFailureKind::Timeout),
            ("proxy connection refused", LoadFailureKind::Proxy),
            ("connection closed", LoadFailureKind::Network),
        ] {
            assert_eq!(
                classify(&glib::Error::new(gio::IOErrorEnum::Failed, text)),
                expected
            );
        }
    }
}
