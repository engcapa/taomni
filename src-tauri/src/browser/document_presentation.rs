//! A native document callback may update its own tab, but it is not a user
//! selection. Refresh presentation only for the tab currently shown in its window.
pub(super) fn refresh_for_selected(
    owner_window: &str,
    selected_tab: Option<&str>,
    event_window: &str,
    event_tab: &str,
    refresh: impl FnOnce(),
) {
    if owner_window == event_window && selected_tab == Some(event_tab) {
        refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn ordinary_background_updates_do_not_request_a_show_or_a_hide() {
        for event in ["finished", "failed", "terminated"] {
            refresh_for_selected("main", Some("reading"), "main", "background", || {
                panic!("{event} must not alter the displayed page");
            });
        }
    }

    #[test]
    fn only_the_current_selection_in_its_own_window_refreshes_once() {
        let calls = Cell::new(0);
        let refresh = || calls.set(calls.get() + 1);
        refresh_for_selected("main", None, "main", "reading", refresh);
        refresh_for_selected("detached", Some("reading"), "main", "reading", refresh);
        refresh_for_selected("main", Some("new"), "main", "reading", refresh);
        assert_eq!(calls.get(), 0);
        refresh_for_selected("detached", Some("reading"), "detached", "reading", refresh);
        assert_eq!(calls.get(), 1);
    }
}
