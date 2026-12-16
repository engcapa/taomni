//! Pure WebView2 payload -> contract mapping helpers (Windows adapter).
//!
//! Keeps the security-relevant classifications in one place so `view.rs`
//! handlers only translate COM arguments and emit events.

use crate::browser::platform::decide::{
    self, LoadFailureKind, NewWindowAction, NewWindowVerdict, WindowNavType,
};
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

/// WebView2 exposes no navigation type for `NewWindowRequested`. A request
/// without a user gesture is treated as a script popup (`Other`) and blocked;
/// a user-initiated request is admitted as a GET link/form tab without opener.
/// This admits gesture-driven `window.open` as a new tab (documented
/// limitation: the engine cannot distinguish it from `target=_blank`).
pub(super) fn classify_popup(uri: &str, user_initiated: bool) -> NewWindowVerdict {
    let action = NewWindowAction {
        uri: uri.to_string(),
        method: "GET".to_string(),
        user_gesture: user_initiated,
        is_redirect: false,
        nav_type: if user_initiated {
            WindowNavType::Link
        } else {
            WindowNavType::Other
        },
    };
    decide::classify_new_window(&action)
}

#[cfg(test)]
mod tests {
    use super::*;
    use webview2_com::Microsoft::Web::WebView2::Win32::*;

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
    fn ungated_popup_is_blocked_and_gesture_link_is_a_request() {
        assert!(matches!(
            classify_popup("https://example.com/", false),
            NewWindowVerdict::Blocked {
                reason: "popup",
                ..
            }
        ));
        assert!(matches!(
            classify_popup("https://example.com/page", true),
            NewWindowVerdict::Request { .. }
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
