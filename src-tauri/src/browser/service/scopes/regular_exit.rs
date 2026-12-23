//! Graceful application exit only. Arm before confirmed finalization retires
//! any window or controller; wait after teardown and before the shell exits.
//! Never interpret released resources as a guarantee that cookies survived.
use super::BrowserRuntime;
use tauri::AppHandle;

pub(crate) struct OriginalSiteReleases {
    #[cfg(windows)]
    watches: Vec<crate::browser::platform::windows::store_release::OwnedStoreRelease>,
}

impl BrowserRuntime {
    pub(crate) fn observe_regular_user_exit(&self, app: &AppHandle) -> OriginalSiteReleases {
        #[cfg(not(windows))]
        let _ = app;
        #[cfg(windows)]
        let mut watches = Vec::new();
        #[cfg(windows)]
        for service in self.all_services() {
            let driver = service.lock().driver.clone();
            if let Some(driver) = driver {
                match driver.observe_owned_regular_exit(app) {
                    Ok(Some(watch)) => watches.push(watch),
                    Ok(None) => {}
                    Err(_) => {
                        tracing::warn!("Regular site release could not be observed before shutdown")
                    }
                }
            }
        }
        OriginalSiteReleases {
            #[cfg(windows)]
            watches,
        }
    }
}

impl OriginalSiteReleases {
    pub(crate) async fn finish(self, app: &AppHandle) {
        #[cfg(not(windows))]
        let _ = app;
        #[cfg(windows)]
        {
            // The original controllers have been closed. All watches can wait
            // at once, off the UI apartment, even with several regular actors.
            let results =
                futures::future::join_all(self.watches.into_iter().map(|w| w.finish())).await;
            for result in results {
                if app.config().identifier == crate::QA_APP_ID {
                    log::info!(target: "taomni::qa::browser_store", "original regular site release: {result:?}");
                }
                if result != crate::browser::platform::windows_release::StoreRelease::Normal {
                    tracing::warn!(
                        "Original regular site process did not confirm a normal release; stored website state is unverified"
                    );
                }
            }
        }
    }
}
