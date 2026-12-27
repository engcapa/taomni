//! A queued open may finish or fail normally without reselecting its former tab.
use super::*;
use crate::browser::tests::guard_support::main_with_mock;
use crate::browser::view_transport::TransportCall;

#[test]
fn an_older_load_claim_keeps_the_newly_selected_page() {
    for mode in ["load", "driver-error", "expired"] {
        let (h, lease, transport) = main_with_mock(true);
        enable_test_engine(&h);
        let shown = h.open_url(&lease, "https://example.org/reading", "Reading");
        h.service.lock().session.tab_mut(&shown).unwrap().view_ready = true;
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
                    layout_seq: 20
                })
            )
            .accepted
        );
        defer_loads(&h);
        let result = open_web(
            &h,
            "main",
            "ordinary-queued-load",
            "https://example.org/other",
        );
        let queued = result.tab_id.expect("queued tab");
        assert!(
            h.apply(
                "main",
                &lease,
                BrowserAction::Select {
                    tab_id: shown.clone()
                }
            )
            .accepted
        );
        assert_eq!(h.active_tab("main", &lease).unwrap().id, shown);
        assert!(records_for(&h, &queued).is_empty());
        match mode {
            "driver-error" => {
                h.service.lock().session.load_schedule.test_fail_next =
                    Some(BrowserError::unavailable("driver-test"));
            }
            "expired" => set_load_clock(&h, Some(now_ms() + OPEN_REQUEST_TIMEOUT_MS + 1)),
            _ => {}
        }
        let start = transport.calls().len();
        h.service.run_scheduled_loads_for_test(None);
        assert_eq!(h.active_tab("main", &lease).unwrap().id, shown);
        assert!(
            !transport.calls().into_iter().skip(start).any(|c| matches!(
                c,
                TransportCall::ShowTab { .. } | TransportCall::HideWindow(_)
            )),
            "the old claim must not touch foreground presentation: {mode}"
        );
        let tab = h.tab("main", &lease, &queued).unwrap();
        if mode == "expired" {
            assert!(records_for(&h, &queued).is_empty());
        } else {
            assert_eq!(records_for(&h, &queued).len(), 1);
        }
        if mode != "load" {
            assert_eq!(tab.phase, TabPhase::Failed);
        }
    }
}
