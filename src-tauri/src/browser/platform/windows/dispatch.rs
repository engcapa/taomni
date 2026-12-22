//! Marshal view and capability access to the owning native UI thread.
use super::*;

pub(super) fn window_hwnd_raw(app: &AppHandle, label: &str) -> Result<usize, BrowserError> {
    let window = app
        .get_webview_window(label)
        .ok_or_else(|| not_found("window"))?;
    let handle = window
        .hwnd()
        .map_err(|_| BrowserError::unavailable("window"))?;
    Ok(handle.0 as usize)
}

pub(super) fn window_hwnd(app: &AppHandle, label: &str) -> Result<HWND, BrowserError> {
    window_hwnd_raw(app, label).map(|raw| HWND(raw as *mut core::ffi::c_void))
}

pub(super) fn dispatch_on_ui<T: Send + 'static>(
    app: &AppHandle,
    ui_tid: u32,
    f: impl FnOnce() -> Result<T, BrowserError> + Send + 'static,
) -> Result<T, BrowserError> {
    if unsafe { GetCurrentThreadId() } == ui_tid {
        return f();
    }
    let (tx, rx) = mpsc::sync_channel::<Result<T, BrowserError>>(1);
    app.run_on_main_thread(move || {
        let _ = tx.send(f());
    })
    .map_err(|_| BrowserError::unavailable("main-thread"))?;
    rx.recv_timeout(MAIN_THREAD_TIMEOUT)
        .map_err(|_| BrowserError::unavailable("main-thread-timeout"))?
}

pub(super) fn ui_thread_of_window(hwnd: HWND) -> u32 {
    unsafe { GetWindowThreadProcessId(hwnd, None) }
}

pub(super) fn dispatch_window<T: Send + 'static>(
    app: &AppHandle,
    inner: Arc<PlatformInner>,
    label: String,
    f: impl FnOnce() -> Result<T, BrowserError> + Send + 'static,
) -> Result<T, BrowserError> {
    let hwnd = window_hwnd(app, &label)?;
    let tid = ui_thread_of_window(hwnd);
    if tid == 0 {
        return Err(BrowserError::unavailable("window"));
    }
    let _ = inner
        .ui_thread
        .compare_exchange(0, tid, Ordering::SeqCst, Ordering::SeqCst);
    dispatch_on_ui(app, tid, f)
}

pub(super) fn dispatch_app<T: Send + 'static>(
    app: &AppHandle,
    inner: Arc<PlatformInner>,
    f: impl FnOnce() -> Result<T, BrowserError> + Send + 'static,
) -> Result<T, BrowserError> {
    let mut tid = inner.ui_thread.load(Ordering::SeqCst);
    if tid == 0 {
        if let Some(hwnd) = app
            .webview_windows()
            .values()
            .find_map(|window| window.hwnd().ok())
        {
            tid = ui_thread_of_window(HWND(hwnd.0));
            if tid != 0 {
                let _ =
                    inner
                        .ui_thread
                        .compare_exchange(0, tid, Ordering::SeqCst, Ordering::SeqCst);
            }
        }
    }
    if tid == 0 {
        // No window exists yet; no UI-thread COM objects can exist either.
        return f();
    }
    dispatch_on_ui(app, tid, f)
}
