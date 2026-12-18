//! Passive evidence for TC-BROWSER-018. Never use event order, a matching
//! URL or proximity to a gesture as a substitute for a shared request ID.
use super::{PlatformInner, environment, handlers::take_uri};
use serde_json::{Value, json};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
use webview2_com::{
    CallDevToolsProtocolMethodCompletedHandler, DevToolsProtocolEventReceivedEventHandler,
};
use windows::core::w;

static NEXT_EVENT: AtomicU64 = AtomicU64::new(1);

#[derive(Clone)]
pub(super) struct Probe(PathBuf, u64);

impl Probe {
    fn record(&self, event: &str, evidence: Value) {
        let seq = NEXT_EVENT.fetch_add(1, Ordering::Relaxed);
        let row = json!({"seq": seq, "view": self.1, "event": event, "evidence": evidence});
        if let Ok(mut log) = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(&self.0)
        {
            let _ = writeln!(log, "{row}");
        }
    }

    pub(super) fn requested(&self, gesture: bool) {
        self.record("NewWindowRequested", json!({"userInitiated": gesture}));
    }
}

pub(super) fn attach(inner: &PlatformInner, webview: &ICoreWebView2) -> Option<Probe> {
    let path = std::env::var_os("TAOMNI_QA_POPUP_LOG")?;
    if inner.app()?.config().identifier != crate::QA_APP_ID
        || std::env::var_os("NEWMOB_DATA_DIR").is_none()
    {
        return None;
    }
    let probe = Probe(path.into(), NEXT_EVENT.fetch_add(1, Ordering::Relaxed));
    probe.record("attach", json!({"engine": environment::engine_info().0}));
    for (name, method) in [
        (
            "frameRequestedNavigation",
            w!("Page.frameRequestedNavigation"),
        ),
        ("windowOpen", w!("Page.windowOpen")),
    ] {
        // The event receiver belongs to this view. Capture no view, app or
        // driver reference in the callback. Closing the view releases it.
        let observer = probe.clone();
        let handler =
            DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else { return Ok(()) };
                let raw = take_uri(|ptr| unsafe { args.ParameterObjectAsJson(ptr) });
                let fields = serde_json::from_str::<Value>(&raw).unwrap_or_default();
                // No URL, window name, page content or form data leaves the callback.
                observer.record(
                    name,
                    json!({
                        "reason": fields.get("reason"),
                        "disposition": fields.get("disposition"),
                        "hasFrameId": fields.get("frameId").is_some(),
                        "hasRequestId": fields.get("requestId").is_some(),
                        "userGesture": fields.get("userGesture").and_then(Value::as_bool),
                    }),
                );
                Ok(())
            }));
        let mut token = 0;
        let subscribed = unsafe {
            webview
                .GetDevToolsProtocolEventReceiver(method)
                .and_then(|receiver| {
                    receiver.add_DevToolsProtocolEventReceived(&handler, &mut token)
                })
        };
        probe.record("subscribe", json!({"name":name,"ok":subscribed.is_ok()}));
    }
    let observer = probe.clone();
    let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, _| {
        observer.record("Page.enable", json!({"ok":result.is_ok()}));
        Ok(())
    }));
    if unsafe { webview.CallDevToolsProtocolMethod(w!("Page.enable"), w!("{}"), &done) }.is_err() {
        probe.record("Page.enable", json!({"ok":false}));
    }
    Some(probe)
}
