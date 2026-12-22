//! Pure WebView2 payload -> contract mapping helpers (Windows adapter).
//!
//! Keeps the security-relevant classifications in one place so `view.rs`
//! handlers only translate COM arguments and emit events.

use crate::browser::platform::decide::LoadFailureKind;
#[cfg(test)]
use crate::browser::platform::decide::{self, NewWindowAction, NewWindowVerdict, WindowNavType};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY, COREWEBVIEW2_PERMISSION_KIND_CAMERA,
    COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ, COREWEBVIEW2_PERMISSION_KIND_FILE_READ_WRITE,
    COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION, COREWEBVIEW2_PERMISSION_KIND_LOCAL_FONTS,
    COREWEBVIEW2_PERMISSION_KIND_MICROPHONE,
    COREWEBVIEW2_PERMISSION_KIND_MIDI_SYSTEM_EXCLUSIVE_MESSAGES,
    COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS,
    COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS, COREWEBVIEW2_PERMISSION_KIND_OTHER_SENSORS,
    COREWEBVIEW2_PERMISSION_KIND_WINDOW_MANAGEMENT, COREWEBVIEW2_PROCESS_FAILED_KIND,
    COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED,
    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE, COREWEBVIEW2_WEB_ERROR_STATUS,
    COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_COMMON_NAME_IS_INCORRECT,
    COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED,
    COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID,
    COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_REVOKED,
    COREWEBVIEW2_WEB_ERROR_STATUS_CLIENT_CERTIFICATE_CONTAINS_ERRORS,
    COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED, COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT,
    COREWEBVIEW2_WEB_ERROR_STATUS_VALID_PROXY_AUTHENTICATION_REQUIRED,
};

/// WebView2 can mark an HTTP error document unsuccessful even though the
/// server returned a response. Keep transport, policy and auth failures separate.
pub(super) fn is_http_document(status: COREWEBVIEW2_WEB_ERROR_STATUS, code: i32) -> bool {
    use webview2_com::Microsoft::Web::WebView2::Win32::*;
    (400..600).contains(&code)
        && !matches!(code, 401 | 407)
        && matches!(
            status,
            COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN
                | COREWEBVIEW2_WEB_ERROR_STATUS_ERROR_HTTP_INVALID_SERVER_RESPONSE
        )
}

/// Map Chromium's navigation-completed status to the shared load-failure
/// classes; TLS failures are never downgraded or ignored.
pub(super) fn map_web_error_status(status: COREWEBVIEW2_WEB_ERROR_STATUS) -> LoadFailureKind {
    if status == COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_COMMON_NAME_IS_INCORRECT
        || status == COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED
        || status == COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID
        || status == COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_REVOKED
        || status == COREWEBVIEW2_WEB_ERROR_STATUS_CLIENT_CERTIFICATE_CONTAINS_ERRORS
    {
        return LoadFailureKind::Tls;
    }
    if status == COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT {
        return LoadFailureKind::Timeout;
    }
    if status == COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED {
        return LoadFailureKind::Cancelled;
    }
    if status == COREWEBVIEW2_WEB_ERROR_STATUS_VALID_PROXY_AUTHENTICATION_REQUIRED {
        return LoadFailureKind::Proxy;
    }
    LoadFailureKind::Network
}

/// Only stable runtime status values are projected; never raw native text.
pub(super) fn certificate_detail(status: COREWEBVIEW2_WEB_ERROR_STATUS) -> Option<&'static str> {
    [
        (
            COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_COMMON_NAME_IS_INCORRECT,
            "cert-hostname",
        ),
        (
            COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED,
            "cert-expired",
        ),
        (
            COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_REVOKED,
            "cert-revoked",
        ),
        (
            COREWEBVIEW2_WEB_ERROR_STATUS_CLIENT_CERTIFICATE_CONTAINS_ERRORS,
            "cert-client",
        ),
    ]
    .into_iter()
    .find_map(|(k, v)| (status == k).then_some(v))
}

/// Stable permission category for `PermissionDenied` events.
pub(super) fn permission_kind(
    kind: webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_PERMISSION_KIND,
) -> &'static str {
    if kind == COREWEBVIEW2_PERMISSION_KIND_MICROPHONE {
        "microphone"
    } else if kind == COREWEBVIEW2_PERMISSION_KIND_CAMERA {
        "camera"
    } else if kind == COREWEBVIEW2_PERMISSION_KIND_GEOLOCATION {
        "geolocation"
    } else if kind == COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS {
        "notifications"
    } else if kind == COREWEBVIEW2_PERMISSION_KIND_CLIPBOARD_READ {
        "clipboard-read"
    } else if kind == COREWEBVIEW2_PERMISSION_KIND_LOCAL_FONTS {
        "local-fonts"
    } else if kind == COREWEBVIEW2_PERMISSION_KIND_OTHER_SENSORS {
        "sensors"
    } else if kind == COREWEBVIEW2_PERMISSION_KIND_MIDI_SYSTEM_EXCLUSIVE_MESSAGES {
        "midi"
    } else if kind == COREWEBVIEW2_PERMISSION_KIND_MULTIPLE_AUTOMATIC_DOWNLOADS {
        "automatic-downloads"
    } else if kind == COREWEBVIEW2_PERMISSION_KIND_FILE_READ_WRITE {
        "file-system-access"
    } else if kind == COREWEBVIEW2_PERMISSION_KIND_AUTOPLAY {
        "autoplay"
    } else if kind == COREWEBVIEW2_PERMISSION_KIND_WINDOW_MANAGEMENT {
        "window-management"
    } else {
        "permission"
    }
}

/// Renderer/browser process failures that leave the page unusable and map to
/// `ProcessTerminated` -> crashed tab. Frame-only, GPU and utility failures do
/// not destroy the main page and are ignored.
pub(super) fn is_page_crash(kind: COREWEBVIEW2_PROCESS_FAILED_KIND) -> bool {
    kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED
        || kind == COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_UNRESPONSIVE
        || kind == COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED
}

/// Guard the independent URL replay policy even though WebView2 now
/// hands off navigation directly. A gesture still cannot justify a GET.
#[cfg(test)]
pub(super) fn classify_popup(uri: &str, user_initiated: bool) -> NewWindowVerdict {
    let action = NewWindowAction {
        uri: uri.to_string(),
        // With a gesture the method is unknown on WebView2; leave it empty so
        // the shared classifier blocks instead of guessing GET. Without a
        // gesture the popup is blocked regardless; the placeholder GET only
        // lets the script-popup reason win after URL validation.
        method: if user_initiated {
            String::new()
        } else {
            "GET".to_string()
        },
        user_gesture: user_initiated,
        is_redirect: false,
        nav_type: WindowNavType::Other,
    };
    decide::classify_new_window(&action)
}

#[cfg(test)]
mod tests {
    use super::*;
    use webview2_com::Microsoft::Web::WebView2::Win32::*;

    #[test]
    fn error_documents_are_distinct_from_transport_and_auth_failures() {
        let status = COREWEBVIEW2_WEB_ERROR_STATUS_ERROR_HTTP_INVALID_SERVER_RESPONSE;
        assert!(is_http_document(status, 500));
        assert!(is_http_document(COREWEBVIEW2_WEB_ERROR_STATUS_UNKNOWN, 404));
        for code in [0, 200, 401, 407, 600] {
            assert!(!is_http_document(status, code));
        }
        for error in [
            COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED,
            COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED,
            COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT,
            COREWEBVIEW2_WEB_ERROR_STATUS_VALID_PROXY_AUTHENTICATION_REQUIRED,
        ] {
            assert!(!is_http_document(error, 500));
        }
    }

    #[test]
    fn tls_and_timeout_statuses_map_to_distinct_failures() {
        assert_eq!(
            map_web_error_status(COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED),
            LoadFailureKind::Tls
        );
        assert_eq!(
            map_web_error_status(COREWEBVIEW2_WEB_ERROR_STATUS_TIMEOUT),
            LoadFailureKind::Timeout
        );
        assert_eq!(
            map_web_error_status(COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED),
            LoadFailureKind::Cancelled
        );
        assert_eq!(
            map_web_error_status(COREWEBVIEW2_WEB_ERROR_STATUS_HOST_NAME_NOT_RESOLVED),
            LoadFailureKind::Network
        );
    }

    #[test]
    fn gesture_does_not_turn_unknown_new_window_method_into_get() {
        assert!(matches!(
            classify_popup("https://example.com/", false),
            NewWindowVerdict::Blocked {
                reason: "popup",
                ..
            }
        ));
        assert!(matches!(
            classify_popup("https://example.com/page", true),
            NewWindowVerdict::Blocked {
                reason: "unknown-method",
                ..
            }
        ));
        assert!(matches!(
            classify_popup("javascript:alert(1)", true),
            NewWindowVerdict::Blocked {
                reason: "unsupported-scheme",
                ..
            }
        ));
        assert!(matches!(
            classify_popup("http://169.254.169.254/latest", true),
            NewWindowVerdict::Blocked {
                reason: "reserved-address",
                ..
            }
        ));
    }
}
