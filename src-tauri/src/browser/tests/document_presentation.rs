//! Drive the ordinary native callback entry with two normal, local harness tabs.
//! The mock records the same ShowTab/HideWindow transport calls as the platform.
use super::guard_support::main_with_mock;
use crate::browser::driver::DriverEvent;
use crate::browser::model::{BrowserAction, BrowserError, BrowserRect, LayoutAction, TabPhase};
use crate::browser::view_transport::TransportCall;

#[test]
fn background_lifecycle_updates_keep_the_selected_native_page() {
    let (h, lease, transport) = main_with_mock(true);
    let bg_url = "https://example.org/background";
    let fg_url = "https://example.org/reading";
    let bg = h.open_url(&lease, bg_url, "Background");
    let fg = h.open_url(&lease, fg_url, "Reading");
    assert!(
        h.apply(
            "main",
            &lease,
            BrowserAction::Layout(LayoutAction {
                rect: BrowserRect {
                    x: 2.0,
                    y: 50.0,
                    width: 700.0,
                    height: 550.0
                },
                visible: true,
                layout_seq: 20,
            })
        )
        .accepted
    );
    let mark_loading = |id: &str, url: &str| {
        let mut inner = h.service.lock();
        let tab = inner.session.tab_mut(id).unwrap();
        tab.phase = TabPhase::Loading;
        tab.pending_url = Some(url.to_owned());
        tab.error = None;
        tab.view_ready = true;
        tab.view_epoch
    };
    let native_calls = |offset: usize| {
        transport
            .calls()
            .into_iter()
            .skip(offset)
            .filter(|c| {
                matches!(
                    c,
                    TransportCall::ShowTab { .. } | TransportCall::HideWindow(_)
                )
            })
            .collect::<Vec<_>>()
    };
    for (event, expected) in [
        (
            DriverEvent::LoadFinished {
                tab_id: bg.clone(),
                url: bg_url.to_owned(),
            },
            TabPhase::Ready,
        ),
        (
            DriverEvent::LoadFailed {
                tab_id: bg.clone(),
                url: bg_url.to_owned(),
                is_main_frame: true,
                error: BrowserError::unavailable("network"),
            },
            TabPhase::Failed,
        ),
        (
            DriverEvent::ProcessTerminated { tab_id: bg.clone() },
            TabPhase::Crashed,
        ),
    ] {
        let epoch = mark_loading(&bg, bg_url);
        let start = transport.calls().len();
        h.service.on_driver_event_from(Some(epoch), event);
        assert_eq!(h.service.lock().session.tab(&bg).unwrap().phase, expected);
        assert_eq!(h.active_tab("main", &lease).unwrap().id, fg);
        assert!(
            native_calls(start).is_empty(),
            "background update must not touch the visible page"
        );
    }
    let epoch = mark_loading(&fg, fg_url);
    let start = transport.calls().len();
    h.service.on_driver_event_from(
        Some(epoch.wrapping_add(1)),
        DriverEvent::LoadFinished {
            tab_id: fg.clone(),
            url: fg_url.to_owned(),
        },
    );
    assert!(
        native_calls(start).is_empty(),
        "a retired observation does nothing"
    );
    h.service.on_driver_event_from(
        Some(epoch),
        DriverEvent::LoadFinished {
            tab_id: fg.clone(),
            url: fg_url.to_owned(),
        },
    );
    assert!(
        matches!(native_calls(start).as_slice(), [TransportCall::ShowTab {window, tab_id}] if window=="main" && tab_id==&fg)
    );
    let start = transport.calls().len();
    h.service.on_driver_event_from(
        Some(epoch),
        DriverEvent::ProcessTerminated { tab_id: fg.clone() },
    );
    assert!(
        matches!(native_calls(start).as_slice(), [TransportCall::HideWindow(window)] if window=="main")
    );
}
