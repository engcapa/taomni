//! Lazy attachment of the native driver and download manager.

use super::*;

impl BrowserService {
    /// Attach the native driver on first browser use. Idempotent; never touches
    /// WebKit until a view is actually ensured.
    ///
    /// The initial route always goes through the same versioned admission as
    /// later changes: only a driver-confirmed `set_proxy` marks the route
    /// `Ready`. A preference-read, resolution or driver failure records
    /// `RouteState::Failed` and blocks native egress; the engine still attaches
    /// so the browser UI can show the retryable error and recovery hooks can
    /// re-resolve a new route later. Any stale result never overwrites a newer
    /// lock or route.
    pub(crate) fn ensure_engine(
        self: &Arc<Self>,
        app: &AppHandle,
        db: &Connection,
        vault: &crate::vault::Vault,
    ) -> Result<(), BrowserError> {
        self.attach_app(app);
        {
            let inner = self.lock();
            if inner.down {
                return Err(BrowserError::unavailable("shutting-down"));
            }
            if inner.driver.is_some() {
                return Ok(());
            }
        }
        let init_lock = self.lock().init_lock.clone();
        let _guard = init_lock.lock().unwrap_or_else(|e| e.into_inner());
        {
            let inner = self.lock();
            if inner.down {
                return Err(BrowserError::unavailable("shutting-down"));
            }
            if inner.driver.is_some() {
                return Ok(());
            }
        }
        let app_proxy_path = {
            let inner = self.lock();
            Self::app_proxy_path(&inner)
        };
        let resolution = match self.settings(db, preferences::read_preferences) {
            Ok(prefs) => Self::resolve_route_for_prefs(&app_proxy_path, &prefs, db, vault),
            Err(error) => Err(error),
        };
        let driver = Arc::new(Driver::new(self.paths.clone()));
        let sender = self.ensure_worker();
        let sink: DriverSink = Arc::new(move |view_epoch: Option<u64>, event: DriverEvent| {
            let _ = sender.send(ServiceEvent::Driver(view_epoch, event));
        });
        driver.attach(app.clone(), sink);
        let version = {
            let mut inner = self.lock();
            if inner.down {
                return Err(BrowserError::unavailable("shutting-down"));
            }
            if inner.driver.is_some() {
                return Ok(());
            }
            inner.driver = Some(driver.clone());
            self.begin_route_apply_locked(&mut inner)
        };
        let locked_now = self.lock().vault_locked;
        let outcome = if locked_now {
            // A pending vault lock wins over initial route resolution: the
            // engine attaches but stays fail-closed until unlock re-checks.
            Err(vault_locked_error())
        } else {
            match resolution {
                Ok(route) => self
                    .apply_route_to_driver(Some(&driver), &route)
                    .map(|()| route),
                Err(error) => Err(error),
            }
        };
        let failed = outcome.is_err();
        let stale = {
            let mut inner = self.lock();
            if inner.network_version != version {
                true
            } else if inner.vault_locked {
                inner.route = RouteState::Failed(vault_locked_error());
                inner.route_applied_version = 0;
                false
            } else {
                match outcome {
                    Ok(route) => {
                        inner.route = RouteState::Ready(route);
                        inner.route_applied_version = version;
                    }
                    Err(error) => {
                        inner.route = RouteState::Failed(error);
                        inner.route_applied_version = 0;
                    }
                }
                false
            }
        };
        if stale {
            // A concurrent vault lock or policy change superseded init.
            self.reconcile_driver(Some(&driver));
        } else if failed {
            // Never leave the engine on a default/old route after a failed
            // init: block native egress and keep the recorded failure.
            let _ = self.block_driver(Some(&driver));
        }
        Ok(())
    }

    /// Create and restore the download manager on first browser use. Restoring
    /// never performs network I/O.
    pub(crate) fn ensure_download(self: &Arc<Self>) -> Result<Arc<DownloadManager>, BrowserError> {
        self.ensure_started()?;
        {
            let inner = self.lock();
            if let Some(manager) = inner.download.as_ref() {
                return Ok(Arc::clone(manager));
            }
        }
        let init_lock = self.lock().init_lock.clone();
        let _guard = init_lock.lock().unwrap_or_else(|e| e.into_inner());
        {
            let inner = self.lock();
            if let Some(manager) = inner.download.as_ref() {
                return Ok(Arc::clone(manager));
            }
        }
        let manager = Arc::new(DownloadManager::new(self.paths.clone()));
        let sender = self.ensure_worker();
        let emit_sender = sender.clone();
        let emit: Arc<dyn Fn(DownloadDelta, String) + Send + Sync> =
            Arc::new(move |delta, owner_window| {
                let _ = emit_sender.send(ServiceEvent::Download(delta, owner_window));
            });
        let weak = Arc::downgrade(self);
        let proxy: Arc<dyn Fn() -> Result<ResolvedEgress, BrowserError> + Send + Sync> =
            Arc::new(move || {
                let service = weak.upgrade().ok_or_else(|| {
                    BrowserError::new(ErrorCode::ProxyFailed, true).detail("route-unset")
                })?;
                service.download_proxy()
            });
        manager.attach(DownloadHooks { emit, proxy });
        let restore_error = manager.restore().err();
        let mut inner = self.lock();
        inner.download = Some(Arc::clone(&manager));
        if let Some(error) = restore_error {
            let detail = error
                .detail_id
                .clone()
                .unwrap_or_else(|| "download-restore".into());
            inner.notices_to_main.push(NoticeDelta {
                tab_id: None,
                code: "STORAGE_FAILED".into(),
                detail_id: Some(detail),
                action: Some("retry".into()),
                url: None,
            });
        }
        Ok(manager)
    }

    /// Start the per-profile browser event worker (idempotent). The worker
    /// owns driver/download callback processing so callbacks never block or
    /// take the state lock on a foreign thread.
    pub(crate) fn ensure_worker(self: &Arc<Self>) -> Sender<ServiceEvent> {
        let mut inner = self.lock();
        if let Some(sender) = inner.event_sender.as_ref() {
            return sender.clone();
        }
        let (sender, receiver) = std::sync::mpsc::channel::<ServiceEvent>();
        let weak = Arc::downgrade(self);
        let spawned = std::thread::Builder::new()
            .name("browser-events".into())
            .spawn(move || {
                while let Ok(event) = receiver.recv() {
                    let Some(service) = weak.upgrade() else {
                        break;
                    };
                    if service.lock().down {
                        break;
                    }
                    match event {
                        ServiceEvent::Driver(view_epoch, event) => {
                            service.on_driver_event_from(view_epoch, event)
                        }
                        ServiceEvent::Download(delta, owner) => {
                            service.emit_download_delta(delta, &owner);
                        }
                    }
                }
            });
        if spawned.is_err() {
            tracing::warn!("Browser event worker could not be started; using direct dispatch");
        }
        inner.event_sender = Some(sender.clone());
        sender
    }
}
