//! Original engine permission callbacks never leave their UI thread. The
//! consumer receives an opaque single-use ID; no JavaScript command can
//! manufacture a request or replay a URL, media stream or device ID.
use super::model::BrowserError;
use std::{
    cell::RefCell,
    collections::HashMap,
    time::{Duration, Instant},
};
const TIME: Duration = Duration::from_secs(55);
type Reply = Box<dyn FnOnce(bool) -> bool>;
struct Original {
    window: String,
    expires: Instant,
    action: Option<Reply>,
}
impl Drop for Original {
    fn drop(&mut self) {
        if let Some(action) = self.action.take() {
            action(false);
        }
    }
}
thread_local! {static REQUESTS:RefCell<HashMap<String,Original>>=RefCell::new(HashMap::new());}
fn take(id: &str) -> Option<Original> {
    REQUESTS.with(|q| q.borrow_mut().remove(id))
}
fn settle(id: &str, window: &str, allow: bool, deadline: Instant) -> bool {
    let owns = REQUESTS.with(|q| q.borrow().get(id).is_some_and(|o| o.window == window));
    if !owns {
        return false;
    }
    let Some(mut o) = take(id) else { return false };
    let valid = Instant::now() < o.expires && Instant::now() < deadline;
    o.action.take().is_some_and(|f| f(allow && valid)) && valid
}
fn keep(window: String, action: Reply) -> Option<String> {
    let original = Original {
        window,
        action: Some(action),
        expires: Instant::now() + TIME,
    };
    let full = REQUESTS.with(|q| q.borrow().len() >= 32);
    if full {
        return None;
    }
    let id = super::session::new_id("site-request");
    REQUESTS.with(|q| q.borrow_mut().insert(id.clone(), original));
    Some(id)
}
#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn track(app: tauri::AppHandle, window: String, action: Reply) -> Option<String> {
    let id = keep(window, action)?;
    let expiry = id.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(TIME).await;
        let _ = app.run_on_main_thread(move || drop(take(&expiry)));
    });
    Some(id)
}
pub(super) fn reply(
    app: &tauri::AppHandle,
    id: &str,
    window: &str,
    allow: bool,
) -> Result<(), BrowserError> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let id = id.to_owned();
    let window = window.to_owned();
    let wait = Duration::from_secs(3);
    let deadline = Instant::now() + wait;
    // Callers are browser/IPC workers. The callback only consults native UI
    // state and never waits on a browser actor mutex. Timeout cannot later allow.
    app.run_on_main_thread(move || {
        let result = settle(&id, &window, allow, deadline);
        let _ = tx.send(result);
    })
    .map_err(|_| BrowserError::unavailable("permission-thread"))?;
    if rx.recv_timeout(wait).unwrap_or(false) {
        Ok(())
    } else {
        Err(BrowserError::stale_owner("site-native-request"))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;
    #[test]
    fn wrong_window_cannot_consume_and_timeout_denies_even_after_dequeue() {
        let answer = Rc::new(Cell::new(None));
        let record = |a: Rc<Cell<Option<bool>>>| {
            Box::new(move |b| {
                a.set(Some(b));
                true
            }) as Reply
        };
        let id = keep("main".into(), record(answer.clone())).unwrap();
        assert!(!settle(&id, "foreign", true, Instant::now() + TIME));
        assert_eq!(answer.get(), None);
        assert!(!settle(&id, "main", true, Instant::now() - TIME));
        assert_eq!(answer.get(), Some(false));
        assert!(!settle(&id, "main", true, Instant::now() + TIME));
        let id = keep("main".into(), record(answer.clone())).unwrap();
        assert!(settle(&id, "main", true, Instant::now() + TIME));
        assert_eq!(answer.get(), Some(true));
        let id = keep("main".into(), record(answer.clone())).unwrap();
        drop(take(&id));
        assert_eq!(answer.get(), Some(false));
    }
}
