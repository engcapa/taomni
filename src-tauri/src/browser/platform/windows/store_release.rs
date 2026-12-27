//! Graceful application exit only. Observe a live regular site's exact WebView2
//! environment before closing its controllers; never poll a system process,
//! traverse profile storage, or wait on the UI thread.
use super::super::{
    site::SitePaths,
    windows_release::{StoreRelease, wait_for_original},
};
use super::{
    PlatformDriver,
    dispatch::dispatch_app,
    state, store_binding,
    store_release_event::{Subscription, subscribe},
};
use crate::browser::model::BrowserError;
use std::{
    cell::RefCell,
    collections::HashMap,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tauri::AppHandle;
use tokio::sync::oneshot;

thread_local! {
    static WATCHES: RefCell<HashMap<u64, Subscription>> = RefCell::new(HashMap::new());
}
static NEXT: AtomicU64 = AtomicU64::new(1);

pub(crate) struct OwnedStoreRelease {
    app: AppHandle,
    key: Option<u64>,
    receiver: Option<oneshot::Receiver<StoreRelease>>,
}
impl OwnedStoreRelease {
    fn disarm(&mut self) -> Option<oneshot::Receiver<()>> {
        let key = self.key.take()?;
        let (send, done) = oneshot::channel();
        self.app
            .run_on_main_thread(move || {
                // Drop, and therefore unregister, outside the registry borrow.
                let sub = WATCHES.with(|w| w.borrow_mut().remove(&key));
                drop(sub);
                let _ = send.send(());
            })
            .ok()?;
        Some(done)
    }

    pub(crate) async fn finish(mut self) -> StoreRelease {
        let result = match self.receiver.take() {
            Some(receiver) => wait_for_original(receiver, Duration::from_secs(8)).await,
            None => StoreRelease::Unconfirmed,
        };
        if let Some(done) = self.disarm() {
            let _ = tokio::time::timeout(Duration::from_secs(1), done).await;
        }
        result
    }
}

impl Drop for OwnedStoreRelease {
    fn drop(&mut self) {
        let _ = self.disarm();
    }
}

impl PlatformDriver {
    pub(crate) fn observe_owned_regular_exit(
        &self,
        app: &AppHandle,
    ) -> Result<Option<OwnedStoreRelease>, BrowserError> {
        if self.inner.paths.private_browser() {
            return Ok(None);
        }
        let inner = self.inner.clone();
        let owned = inner.clone();
        let app_for_watch = app.clone();
        dispatch_app(app, inner, move || {
            let Some(webview) = state::first_webview(owned.id) else {
                return Ok(None);
            };
            let error = || BrowserError::unavailable("site-release-unconfirmed");
            let (env, _) = state::env_get(owned.id).ok_or_else(error)?;
            store_binding::check_view(&webview, &SitePaths::for_profile(&owned.paths).data, false)?;
            let key = NEXT
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
                .map_err(|_| error())?;
            let (subscription, receiver) = subscribe(&env, &webview).ok_or_else(error)?;
            WATCHES.with(|w| w.borrow_mut().insert(key, subscription));
            Ok(Some(OwnedStoreRelease {
                app: app_for_watch,
                key: Some(key),
                receiver: Some(receiver),
            }))
        })
    }
}
