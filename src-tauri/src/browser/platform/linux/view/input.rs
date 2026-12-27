//! Keyboard adapter (design §3.3) and find-controller wiring.

use super::super::super::keymap::{self, KeyStroke};
use super::super::PlatformInner;
use super::super::state::{FindState, ViewRuntime, emit_view_event, live_document_epoch};
use crate::browser::driver::DriverEvent;
use crate::browser::model::BrowserError;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use webkit2gtk::glib;
use webkit2gtk::*;

// ---------------------------------------------------------------------------
// Keyboard adapter
// ---------------------------------------------------------------------------

pub(super) fn connect_keyboard(
    web_view: &WebView,
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    runtime: &Rc<RefCell<ViewRuntime>>,
    retired: &Rc<Cell<bool>>,
) {
    let inner = inner.clone();
    let tab_id = tab_id.to_string();
    let runtime = runtime.clone();
    let retired = retired.clone();
    web_view.connect_key_press_event(move |_view, event| {
        let Some(view_epoch) = live_document_epoch(&runtime, &retired) else {
            return glib::Propagation::Proceed;
        };
        handle_key_press(&inner, &tab_id, view_epoch, event)
    });
}

fn handle_key_press(
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    view_epoch: u64,
    event: &gtk::gdk::EventKey,
) -> glib::Propagation {
    if event.is_modifier() {
        return glib::Propagation::Proceed;
    }
    let modifiers = event.state();
    let ctrl = modifiers.contains(gtk::gdk::ModifierType::CONTROL_MASK);
    let alt = modifiers.contains(gtk::gdk::ModifierType::MOD1_MASK);
    let shift = modifiers.contains(gtk::gdk::ModifierType::SHIFT_MASK);
    let meta = modifiers.contains(gtk::gdk::ModifierType::MOD4_MASK);
    // X11 Mod5 is AltGr; never treat AltGr input as a browser shortcut.
    let altgr = modifiers.contains(gtk::gdk::ModifierType::MOD5_MASK);
    if altgr || meta {
        return glib::Propagation::Proceed;
    }
    let keyval = event.keyval();
    let mut key = keyval
        .to_unicode()
        .and_then(keymap::normalize_char)
        .or_else(|| {
            keyval
                .name()
                .and_then(|name| keymap::normalize_named_key(name.as_str()))
        });
    if key.is_none() && (ctrl || alt) {
        // Non-Latin layout: map Ctrl/Alt shortcuts by physical US-QWERTY
        // keycode so e.g. Ctrl+L keeps working on a Cyrillic layout.
        key = keymap::us_key_for_keycode(event.hardware_keycode()).map(str::to_string);
    }
    let Some(key) = key else {
        return glib::Propagation::Proceed;
    };
    let stroke = KeyStroke {
        key,
        ctrl,
        alt,
        shift,
        meta,
        altgr,
    };
    match keymap::command_for_stroke(&stroke) {
        Some(command) => {
            emit_view_event(
                inner,
                view_epoch,
                DriverEvent::Command {
                    tab_id: tab_id.to_string(),
                    command: command.to_string(),
                },
            );
            glib::Propagation::Stop
        }
        None => glib::Propagation::Proceed,
    }
}

// ---------------------------------------------------------------------------
// Find
// ---------------------------------------------------------------------------

pub(super) fn connect_find(
    web_view: &WebView,
    inner: &Arc<PlatformInner>,
    tab_id: &str,
    runtime: &Rc<RefCell<ViewRuntime>>,
    retired: &Rc<Cell<bool>>,
) {
    let Some(controller) = web_view.find_controller() else {
        return;
    };
    {
        let inner = inner.clone();
        let tab_id = tab_id.to_string();
        let runtime = runtime.clone();
        let retired = retired.clone();
        controller.connect_found_text(move |_controller, match_num| {
            let Some(view_epoch) = live_document_epoch(&runtime, &retired) else {
                return;
            };
            let event = {
                let mut state = runtime.borrow_mut();
                state.find.current = match_num as i32;
                state.find.failed = false;
                DriverEvent::FindResult {
                    tab_id: tab_id.clone(),
                    query: state.find.query.clone(),
                    matches: state.find.matches,
                    current: state.find.current,
                    failed: false,
                }
            };
            emit_view_event(&inner, view_epoch, event);
        });
    }
    {
        let inner = inner.clone();
        let tab_id = tab_id.to_string();
        let runtime = runtime.clone();
        let retired = retired.clone();
        controller.connect_failed_to_find_text(move |_controller| {
            let Some(view_epoch) = live_document_epoch(&runtime, &retired) else {
                return;
            };
            let event = {
                let mut state = runtime.borrow_mut();
                state.find.failed = true;
                state.find.current = 0;
                DriverEvent::FindResult {
                    tab_id: tab_id.clone(),
                    query: state.find.query.clone(),
                    matches: state.find.matches,
                    current: 0,
                    failed: true,
                }
            };
            emit_view_event(&inner, view_epoch, event);
        });
    }
    {
        let inner = inner.clone();
        let tab_id = tab_id.to_string();
        let runtime = runtime.clone();
        let retired = retired.clone();
        controller.connect_counted_matches(move |_controller, count| {
            let Some(view_epoch) = live_document_epoch(&runtime, &retired) else {
                return;
            };
            let event = {
                let mut state = runtime.borrow_mut();
                state.find.matches = count as i32;
                DriverEvent::FindResult {
                    tab_id: tab_id.clone(),
                    query: state.find.query.clone(),
                    matches: state.find.matches,
                    current: state.find.current,
                    failed: state.find.failed,
                }
            };
            emit_view_event(&inner, view_epoch, event);
        });
    }
}

/// Run or advance a find query. A different text (or the first query) starts a
/// new search; repeating the current text with `forward` moves to the next or
/// previous match. Results arrive asynchronously via `FindResult` events.
pub(crate) fn run_find(
    view: &WebView,
    runtime: &Rc<RefCell<ViewRuntime>>,
    text: &str,
    forward: bool,
) -> Result<(), BrowserError> {
    let controller = view
        .find_controller()
        .ok_or_else(|| BrowserError::unavailable("find"))?;
    let fresh = {
        let mut state = runtime.borrow_mut();
        if state.find.query != text {
            state.find.query = text.to_string();
            state.find.matches = 0;
            state.find.current = 0;
            state.find.failed = false;
            true
        } else {
            false
        }
    };
    if fresh {
        let options = (FindOptions::CASE_INSENSITIVE | FindOptions::WRAP_AROUND).bits();
        controller.search(text, options, 1000);
    } else if forward {
        controller.search_next();
    } else {
        controller.search_previous();
    }
    Ok(())
}

/// Finish the find session, remove highlights and emit a cleared result so the
/// trusted find bar can close/hide its count.
pub(crate) fn clear_find(
    view: &WebView,
    runtime: &Rc<RefCell<ViewRuntime>>,
    inner: &Arc<PlatformInner>,
    tab_id: &str,
) {
    if let Some(controller) = view.find_controller() {
        controller.search_finish();
    }
    let view_epoch = {
        let mut state = runtime.borrow_mut();
        state.find = FindState::default();
        state.view_epoch
    };
    emit_view_event(
        inner,
        view_epoch,
        DriverEvent::FindResult {
            tab_id: tab_id.to_string(),
            query: String::new(),
            matches: 0,
            current: 0,
            failed: false,
        },
    );
}
