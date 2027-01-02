//! Registry-owned host lifecycle, supervision and correlated request dispatch.

use super::*;
use std::sync::atomic::Ordering;
use std::time::Duration;

#[cfg(test)]
mod restart_tests;

#[derive(Debug)]
pub(super) struct RuntimeHost {
    pub(super) process: Mutex<host::HostProcess>,
    pub(super) identity: RwLock<Option<taomni_plugin_services::AuthorizedHost>>,
    pub(super) cancellation: host::HostCancellation,
    pub(super) manifest: ModuleManifest,
    pub(super) directory: PathBuf,
    // This capability belongs to one activation and never survives its host
    // record. A stopped test double has no authority to launch a process.
    restart_trust: Option<verify::InstalledTrust>,
}

#[cfg(test)]
impl RuntimeHost {
    pub(super) fn stopped_for_test(manifest: ModuleManifest) -> Self {
        let process = host::HostProcess::stopped_for_registry_test();
        Self {
            cancellation: process.cancellation_handle(),
            process: Mutex::new(process),
            identity: RwLock::new(None),
            manifest,
            directory: PathBuf::new(),
            restart_trust: None,
        }
    }
}

impl PluginRegistry {
    // An authenticated running host already has its registry record. Avoid lazy
    // discovery here; it may hold its mutex across all other modules.
    fn current_runtime(&self, runtime: &Arc<RuntimeHost>) -> bool {
        let slug = &runtime.manifest.slug;
        let enabled = self
            .records
            .read()
            .expect("plugin registry lock poisoned")
            .get(slug)
            .is_some_and(|record| {
                record.state == LifecycleState::Enabled && record.manifest == runtime.manifest
            });
        enabled
            && self.active_directory(slug).ok().as_ref() == Some(&runtime.directory)
            && self
                .hosts
                .lock()
                .expect("plugin host lock poisoned")
                .get(slug)
                .is_some_and(|current| Arc::ptr_eq(current, runtime))
    }

    /// Keep pointer changes serialized across desktop processes until spawn.
    /// The lifecycle guard is held by the supervisor throughout this operation.
    fn guard_restart(&self, runtime: &Arc<RuntimeHost>) -> Result<fs::File, PluginError> {
        let mutation = install::ModuleInstaller::new(&self.root).lock_mutations()?;
        let trust = runtime
            .restart_trust
            .as_ref()
            .ok_or_else(|| PluginError::HostUnavailable(runtime.manifest.slug.clone()))?;
        trust.reverify_for_restart(&runtime.directory, &runtime.manifest)?;
        if !self.current_runtime(runtime) {
            return Err(PluginError::Disabled(runtime.manifest.slug.clone()));
        }
        Ok(mutation)
    }

    /// A single weak monitor follows the application-owned registry. It never
    /// holds the hosts map or records lock while invoking a process adapter.
    pub fn start_supervision(self: &Arc<Self>) {
        if self.monitor_started.swap(true, Ordering::AcqRel) {
            return;
        }
        let registry = Arc::downgrade(self);
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(100));
                let Some(registry) = registry.upgrade() else {
                    break;
                };
                if registry.shutting_down.load(Ordering::Acquire) {
                    break;
                }
                if registry.quiescence.load(Ordering::Acquire) != 0 {
                    continue;
                }
                let hosts = registry
                    .hosts
                    .lock()
                    .expect("plugin host lock poisoned")
                    .values()
                    .cloned()
                    .collect::<Vec<_>>();
                for runtime in hosts {
                    let Ok(_lifecycle) = registry.lifecycle.try_lock() else {
                        continue;
                    };
                    if registry.shutting_down.load(Ordering::Acquire)
                        || registry.quiescence.load(Ordering::Acquire) != 0
                    {
                        break;
                    }
                    let Ok(mut process) = runtime.process.try_lock() else {
                        continue;
                    };
                    if !registry.current_runtime(&runtime) {
                        if let Err(error) = process.stop_invalid_runtime(
                            stop_deadline(),
                            host::HostFailureReason::StaleRuntime,
                        ) {
                            log::warn!("plugin stale-host cleanup unconfirmed: {error}");
                        }
                        continue;
                    }
                    if matches!(process.tick(), host::HostTick::RestartReady { .. }) {
                        let Ok(_mutation) = registry.guard_restart(&runtime) else {
                            log::warn!("plugin restart denied: installed package changed");
                            if let Err(error) = process.stop_invalid_runtime(
                                stop_deadline(),
                                host::HostFailureReason::UntrustedPackage,
                            ) {
                                log::warn!("plugin untrusted-host cleanup unconfirmed: {error}");
                            }
                            continue;
                        };
                        if registry.shutting_down.load(Ordering::Acquire)
                            || registry.quiescence.load(Ordering::Acquire) != 0
                        {
                            continue;
                        }
                        // Requests are never replayed. Restart only restores the
                        // transport for a subsequent explicitly issued command.
                        if let Err(error) = process.restart() {
                            log::warn!("plugin host restart failed: {error}");
                        }
                        *runtime.identity.write().expect("plugin identity poisoned") =
                            process.authorized_host().cloned();
                    }
                }
            }
        });
    }

    /// Last redacted retirement event for diagnostics; never wait on an
    /// in-flight host request, or start a new host just to read diagnostics.
    pub(crate) fn last_host_failure(&self, slug: &str) -> Option<host::HostFailure> {
        let runtime = self.hosts.lock().ok()?.get(slug).cloned()?;
        let process = runtime.process.try_lock().ok()?;
        process.last_failure().cloned()
    }

    pub(super) fn host_for(
        &self,
        slug: &str,
        record: &PluginRecord,
    ) -> Result<Arc<RuntimeHost>, PluginError> {
        let _lifecycle = self
            .lifecycle
            .lock()
            .expect("plugin lifecycle lock poisoned");
        self.host_for_locked(slug, record)
    }

    pub(super) fn host_for_locked(
        &self,
        slug: &str,
        record: &PluginRecord,
    ) -> Result<Arc<RuntimeHost>, PluginError> {
        if (self.shutting_down.load(Ordering::Acquire)
            || self.quiescence.load(Ordering::Acquire) != 0)
        {
            return Err(PluginError::HostUnavailable(slug.into()));
        }
        let current = self.enabled_record(slug)?;
        if current.manifest != record.manifest {
            return Err(PluginError::Disabled(slug.into()));
        }
        let host_name = record
            .manifest
            .entry
            .host
            .as_deref()
            .ok_or_else(|| PluginError::HostUnavailable(slug.to_owned()))?;
        if let Some(runtime) = self
            .hosts
            .lock()
            .expect("plugin host lock poisoned")
            .get(slug)
        {
            return Ok(runtime.clone());
        }
        let (working_dir, host_path, trust) = self.host_location(slug, host_name)?;
        let verified = trust.manifest();
        let services = self
            .services
            .as_ref()
            .map(|services| services.host_config(verified))
            .transpose()?
            .flatten();
        let profile = self.data_profile()?;
        let diagnostics_path = profile
            .path()
            .join("cache/diagnostics/plugin-host-runtime.jsonl");
        let generation = crate::runtime::generation::current(profile.path())
            .map_err(PluginError::HostRequest)?;
        let owner = taomni_profile_locks::PluginSlug::parse(verified.slug.clone())
            .map_err(|error| PluginError::HostRequest(error.to_string()))?;
        let mut supervisor = host::HostSupervisorConfig::default();
        if verified.slug == taomni_mail_api::SLUG
            && verified.commands.contains(taomni_mail_api::CHECK_INCOMING)
        {
            supervisor.request_timeout = taomni_mail_api::HOST_REQUEST_TIMEOUT;
        } else if verified.slug == crate::vnc::MODULE_SLUG {
            // Allow for the RFB security and authentication waits in the host.
            supervisor.request_timeout = Duration::from_secs(65);
        }
        let mut process = host::HostProcess::start_profiled(
            host::HostProfileConfig::new(profile, owner, generation)
                .with_browser_index(trust.browser_index_digest()),
            &record.manifest.id,
            &record.manifest.version,
            &host_path,
            &working_dir,
            &record.manifest.commands.iter().cloned().collect::<Vec<_>>(),
            &record
                .manifest
                .permissions
                .iter()
                .cloned()
                .collect::<Vec<_>>(),
            supervisor,
            services,
        )
        .map_err(|error| match error {
            host::HostProcessError::NoExec(_) => PluginError::Rpc {
                code: error.rpc_code(),
                message: format!("{slug}: {error}"),
            },
            _ => PluginError::HostUnavailable(format!("{slug}: {error}")),
        })?;
        process.set_failure_sink(move |failure| {
            if crate::runtime::diagnostic_log::append_json_line(&diagnostics_path, failure).is_err()
            {
                log::warn!("plugin runtime diagnostic persistence unavailable");
            }
        });
        let runtime = Arc::new(RuntimeHost {
            identity: RwLock::new(process.authorized_host().cloned()),
            cancellation: process.cancellation_handle(),
            process: Mutex::new(process),
            manifest: record.manifest.clone(),
            directory: working_dir,
            restart_trust: Some(trust),
        });
        self.hosts
            .lock()
            .expect("plugin host lock poisoned")
            .insert(slug.to_owned(), runtime.clone());
        Ok(runtime)
    }

    pub(super) fn active_directory(&self, slug: &str) -> Result<PathBuf, PluginError> {
        let pointer = install::ModuleInstaller::new(&self.root).active_pointer(slug)?;
        let version = pointer
            .active_version
            .ok_or_else(|| PluginError::NotFound(slug.into()))?;
        Ok(self.root.join(slug).join("versions").join(version))
    }

    /// Recheck the installed host before launching an advertised secondary entrypoint.
    #[cfg(target_os = "macos")]
    pub(crate) fn launch_verified_mode<T>(
        &self,
        slug: &str,
        version: &str,
        command: &str,
        launch: impl FnOnce(PathBuf) -> std::io::Result<T>,
    ) -> Result<T, PluginError> {
        let _lifecycle = self
            .lifecycle
            .lock()
            .expect("plugin lifecycle lock poisoned");
        let _mutation = install::ModuleInstaller::new(&self.root).lock_mutations()?;
        let record = self.enabled_record(slug)?;
        if record.manifest.version != version {
            return Err(PluginError::HostUnavailable(format!(
                "{slug} changed version while starting its secondary entrypoint"
            )));
        }
        if !record.manifest.commands.contains(command) {
            return Err(PluginError::CommandDenied {
                slug: slug.into(),
                command: command.into(),
            });
        }
        let host = record
            .manifest
            .entry
            .host
            .as_deref()
            .ok_or_else(|| PluginError::HostUnavailable(slug.into()))?;
        let (_, executable, _) = self.host_location(slug, host)?;
        launch(executable).map_err(|error| PluginError::HostUnavailable(error.to_string()))
    }

    fn host_location(
        &self,
        slug: &str,
        host_name: &str,
    ) -> Result<(PathBuf, PathBuf, verify::InstalledTrust), PluginError> {
        let working_dir = self.active_directory(slug)?;
        let verified = verify::InstalledTrust::verify(&working_dir, current_platform())?;
        if self
            .get(slug)
            .is_none_or(|record| &record.manifest != verified.manifest())
        {
            return Err(PluginError::InvalidManifest(
                "active host manifest changed; refresh modules".into(),
            ));
        }
        validate_relative_path(host_name)?;
        let host_path = working_dir.join(host_name);
        if !host_path.is_file() {
            return Err(PluginError::HostUnavailable(format!(
                "host executable is missing: {}",
                host_path.display()
            )));
        }
        Ok((working_dir, host_path, verified))
    }
}

fn stop_deadline() -> std::time::Instant {
    std::time::Instant::now() + Duration::from_secs(5)
}
