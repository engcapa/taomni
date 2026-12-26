//! Lazy attachment of the native driver and download manager.

use super::*;

mod initial_route;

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
        let driver = Arc::new(Driver::new(self.paths.clone()));
        let sender = self.ensure_worker();
        let clock = self.lock().history_clock.clone();
        let sink: DriverSink = Arc::new(move |view_epoch: Option<u64>, event: DriverEvent| {
            let _ = sender.send(ServiceEvent::Driver(view_epoch, event, clock.capture()));
        });
        driver.attach(app.clone(), sink);
        // init_lock owns this unpublished driver. Preference and vault writers
        // need not wait for WebKit, and no user view may use a stale candidate.
        let stamp = |i: &Inner| initial_route::Stamp {
            version: i.network_version,
            vault_locked: i.vault_locked,
        };
        let active = |i: &Inner| {
            if i.down {
                Err(BrowserError::unavailable("shutting-down"))
            } else if i.exiting {
                Err(BrowserError::unavailable("exiting"))
            } else {
                Ok(())
            }
        };
        initial_route::stage(
            || {
                let i = self.lock();
                active(&i)?;
                Ok((stamp(&i), Self::app_proxy_path(&i)))
            },
            |captured, path| {
                let outcome = if captured.vault_locked {
                    Err(vault_locked_error())
                } else {
                    self.settings(db, preferences::read_preferences)
                        .and_then(|p| Self::resolve_route_for_prefs(&path, &p, db, vault))
                        .and_then(|r| self.apply_route_to_driver(Some(&driver), &r).map(|()| r))
                };
                if outcome.is_err()
                    && let Err(e) = self.block_driver(Some(&driver))
                {
                    return Err(block_unconfirmed_error(&e));
                }
                outcome
            },
            |captured, outcome| {
                let mut i = self.lock();
                active(&i)?;
                if stamp(&i) != captured {
                    return Ok(false);
                }
                let version = self.begin_route_apply_locked(&mut i);
                // Attachment after a failed apply stays available for the
                // normal recovery UI. commit records Failed and never admits.
                let _ = self.commit_route_apply_locked(&mut i, version, outcome);
                i.driver = Some(driver.clone());
                Ok(true)
            },
            || {
                self.block_driver(Some(&driver))
                    .map_err(|e| block_unconfirmed_error(&e))
            },
            route_changed_error,
        )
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
                        ServiceEvent::Driver(view_epoch, event, arrival) => {
                            service.process_driver_event(view_epoch, event, arrival)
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
