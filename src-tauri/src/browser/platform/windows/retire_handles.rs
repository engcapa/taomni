//! Release the owned controller on its existing WebView2 UI apartment.
//! Stop is best effort during shutdown; Close is the release acknowledgement.
//! This does not clear website data or claim that the browser process exited.
use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2, ICoreWebView2Controller};

pub(super) fn stop_and_close(
    webview: &ICoreWebView2,
    controller: &ICoreWebView2Controller,
) -> bool {
    unsafe {
        let _ = webview.Stop();
        controller.Close().is_ok()
    }
}
