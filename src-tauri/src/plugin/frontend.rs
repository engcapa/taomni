//! Serve the active signed frontend through the registry trust boundary.

use super::*;

mod mail;
pub(crate) use mail::MailActor;

#[derive(Debug, Default)]
pub(super) struct PackageTrust(Mutex<Option<Arc<verify::InstalledTrust>>>);

pub(super) type TrustCache = HashMap<PathBuf, Arc<PackageTrust>>;

impl PackageTrust {
    pub(super) fn matches_installed(&self, trusted: &verify::InstalledTrust) -> bool {
        self.0.lock().is_ok_and(|cache| {
            cache.as_ref().is_some_and(|original| {
                original.archive_sha256() == trusted.archive_sha256()
                    && original.same_payload(trusted)
            })
        })
    }

    pub(super) fn from_installed(trusted: verify::InstalledTrust) -> Self {
        Self(Mutex::new(Some(Arc::new(trusted))))
    }
}

struct ActivePackage {
    manifest: ModuleManifest,
    directory: PathBuf,
    trust: Arc<PackageTrust>,
}

impl ActivePackage {
    fn verified(&self) -> Result<Arc<verify::InstalledTrust>, PluginError> {
        let mut cache = self.trust.0.lock().expect("plugin package lock poisoned");
        if let Some(trusted) = cache.as_ref() {
            if trusted.manifest() == &self.manifest {
                return Ok(trusted.clone());
            }
            return Err(PluginError::InvalidManifest(
                "cached frontend manifest differs from registry".into(),
            ));
        }
        let trusted = Arc::new(verify::InstalledTrust::verify(
            &self.directory,
            current_platform(),
        )?);
        if trusted.manifest() != &self.manifest {
            return Err(PluginError::InvalidManifest(
                "active frontend manifest changed".into(),
            ));
        }
        *cache = Some(trusted.clone());
        Ok(trusted)
    }
}

/// Pin one installed frontend without retaining its package after disable
/// or removal. Reinstalling an identical version creates a new trust object.
pub(crate) struct FrontendPin {
    trust: std::sync::Weak<PackageTrust>,
}

#[cfg(test)]
impl FrontendPin {
    pub(crate) fn detached() -> Self {
        Self {
            trust: std::sync::Weak::new(),
        }
    }
}

impl PluginRegistry {
    pub(crate) fn pin_frontend(
        &self,
        slug: &str,
        version: &str,
        required: &[&str],
    ) -> Result<FrontendPin, PluginError> {
        let _lock = self
            .lifecycle
            .lock()
            .expect("plugin lifecycle lock poisoned");
        let active = self.active_package_locked(slug, version)?;
        let verified = active.verified()?;
        if required.is_empty()
            || !required
                .iter()
                .all(|path| path.starts_with("frontend/") && verified.contains_file(path))
        {
            return Err(PluginError::InvalidManifest(
                "Missing signed renderer assets".into(),
            ));
        }
        Ok(FrontendPin {
            trust: Arc::downgrade(&active.trust),
        })
    }

    /// Closure must not reenter the registry, perform I/O or wait for a worker.
    pub(crate) fn with_pinned_frontend<T>(
        &self,
        pin: &FrontendPin,
        slug: &str,
        version: &str,
        publish: impl FnOnce() -> T,
    ) -> Result<T, PluginError> {
        let _lock = self
            .lifecycle
            .lock()
            .expect("plugin lifecycle lock poisoned");
        let active = self.active_package_locked(slug, version)?;
        if !std::sync::Weak::ptr_eq(&pin.trust, &Arc::downgrade(&active.trust)) {
            return Err(PluginError::HostUnavailable(slug.into()));
        }
        active.verified()?;
        Ok(publish())
    }
}

impl PluginRegistry {
    /// Same-realm renderers use the verified active package. Hold a reference
    /// to this activation so a disable/re-enable at the same version cannot
    /// take over a link that was awaiting a user decision.
    pub(crate) fn link_activation(
        &self,
        slug: &str,
        kind: Option<&str>,
    ) -> Result<Arc<dyn Send + Sync>, PluginError> {
        self.frontend_activation(slug, kind, false)
            .map(|(activation, _)| activation)
    }

    /// An address typed in the installed browser needs the signed egress
    /// permission. This does not authorize external link handoff.
    pub(crate) fn browser_page_activation(&self) -> Result<Arc<dyn Send + Sync>, PluginError> {
        self.browser_package().map(|(activation, _)| activation)
    }

    pub(crate) fn browser_package(&self) -> Result<(Arc<dyn Send + Sync>, String), PluginError> {
        self.frontend_activation("tao-browser", Some("tao-browser"), true)
    }

    pub(crate) fn browser_host_running(&self) -> bool {
        self.hosts
            .lock()
            .expect("plugin hosts lock poisoned")
            .contains_key("tao-browser")
    }

    pub(crate) fn browser_policy_supported(&self) -> bool {
        self.get("tao-browser")
            .is_some_and(|item| core_version_at_least(&item.manifest.version, "0.2.0"))
    }

    fn frontend_activation(
        &self,
        slug: &str,
        kind: Option<&str>,
        egress: bool,
    ) -> Result<(Arc<dyn Send + Sync>, String), PluginError> {
        let _lifecycle = self
            .lifecycle
            .lock()
            .expect("plugin lifecycle lock poisoned");
        let record = self.enabled_record(slug)?;
        if record.reason.is_some()
            || (egress && !record.manifest.permissions.contains("network.egress"))
            || record.manifest.entry.frontend.is_none()
            || record.manifest.slug != slug
            || record.manifest.id != format!("taomni-plugin-{slug}")
            || kind.is_some_and(|kind| !record.manifest.tabs.iter().any(|tab| tab.kind == kind))
        {
            return Err(PluginError::Disabled(slug.to_owned()));
        }
        let active = self.active_package_locked(slug, &record.manifest.version)?;
        let package = active.verified()?;
        Ok((active.trust, package.archive_sha256.clone()))
    }

    pub(super) fn has_verified_client_locked(&self, slug: &str, start: &str, test: &str) -> bool {
        let Ok(record) = self.enabled_record(slug) else {
            return false;
        };
        record.manifest.entry.frontend.is_some()
            && record.manifest.commands.contains(start)
            && record.manifest.commands.contains(test)
            && self.active_directory(slug).ok().is_some_and(|path| {
                verify::verify_installed(&path, current_platform())
                    .is_ok_and(|manifest| manifest == record.manifest)
            })
    }

    pub(super) fn frontend_asset(
        &self,
        slug: &str,
        version: &str,
        relative: &str,
    ) -> Result<Vec<u8>, PluginError> {
        validate_relative_path(relative)?;
        if !relative.starts_with("frontend/") {
            return Err(PluginError::InvalidManifest(
                "only frontend assets can be served".into(),
            ));
        }
        self.read_active_frontend(slug, version, |trusted| trusted.read_file(relative))
    }

    fn read_active_frontend<T>(
        &self,
        slug: &str,
        version: &str,
        read: impl FnOnce(&verify::InstalledTrust) -> Result<T, verify::TrustError>,
    ) -> Result<T, PluginError> {
        let snapshot = {
            let _gate = self
                .lifecycle
                .lock()
                .expect("plugin lifecycle lock poisoned");
            self.active_package_locked(slug, version)?
        };
        // Hashing or reading a large editor must not block an unrelated document lease.
        let verified = snapshot.verified()?;
        let result = read(&verified)?;
        let _gate = self
            .lifecycle
            .lock()
            .expect("plugin lifecycle lock poisoned");
        let active = self.active_package_locked(slug, version)?;
        if !Arc::ptr_eq(&snapshot.trust, &active.trust) || active.manifest != snapshot.manifest {
            return Err(PluginError::InvalidManifest(
                "frontend changed while reading its asset".into(),
            ));
        }
        Ok(result)
    }

    pub(crate) fn with_active_package<T>(
        &self,
        slug: &str,
        version: &str,
        inspect: impl FnOnce(&verify::InstalledTrust) -> Result<T, verify::TrustError>,
    ) -> Result<T, PluginError> {
        let _lifecycle = self
            .lifecycle
            .lock()
            .expect("plugin lifecycle lock poisoned");
        let verified = self.active_package_locked(slug, version)?.verified()?;
        Ok(inspect(&verified)?)
    }

    fn active_package_locked(
        &self,
        slug: &str,
        version: &str,
    ) -> Result<ActivePackage, PluginError> {
        let record = self.enabled_record(slug)?;
        if record.manifest.version != version {
            return Err(PluginError::InvalidManifest(
                "frontend version is no longer active; reopen the module".into(),
            ));
        }
        // Mark before returning a package or releasing the lifecycle gate.
        // A partially delivered ESM entry may outlive its tab or a registry scan.
        self.note_renderer_access(slug);
        let directory = self.active_directory(slug)?;
        let trust = self
            .frontend_trust
            .write()
            .expect("plugin asset lock poisoned")
            .entry(directory.clone())
            .or_default()
            .clone();
        Ok(ActivePackage {
            manifest: record.manifest,
            directory,
            trust,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::verify::test_support::verified_package;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn only_the_enabled_signed_tab_declaration_can_activate_a_detached_link() {
        let profile = tempfile::tempdir().unwrap();
        let registry = PluginRegistry::new(profile.path());
        let manifest: ModuleManifest =
            serde_json::from_str(include_str!("../../plugins/hello-plugin/module.json")).unwrap();
        let slug = manifest.slug.as_str();
        let kind = Some("hello-plugin");
        registry
            .install_verified(&verified_package(&manifest))
            .unwrap();
        registry.set_enabled(slug, true).unwrap();
        assert!(registry.link_activation(slug, kind).is_ok());
        assert!(registry.link_activation(slug, Some("mail")).is_err());
        assert!(registry.link_activation("mail", kind).is_err());
        registry.set_enabled(slug, false).unwrap();
        assert!(registry.link_activation(slug, kind).is_err());
    }

    #[test]
    fn a_new_signed_activation_cannot_finish_a_previous_link_at_the_same_version() {
        let profile = tempfile::tempdir().unwrap();
        let registry = PluginRegistry::new(profile.path());
        let manifest: ModuleManifest =
            serde_json::from_str(include_str!("../../plugins/taoffice-word/module.json")).unwrap();
        let slug = manifest.slug.as_str();
        assert!(registry.link_activation(slug, None).is_err());
        registry
            .install_verified(&verified_package(&manifest))
            .unwrap();
        registry.set_enabled(slug, true).unwrap();
        let first = registry.link_activation(slug, None).unwrap();
        assert!(Arc::ptr_eq(
            &first,
            &registry.link_activation(slug, None).unwrap()
        ));
        registry.set_enabled(slug, false).unwrap();
        assert!(registry.link_activation(slug, None).is_err());
        registry.set_enabled(slug, true).unwrap();
        assert!(!Arc::ptr_eq(
            &first,
            &registry.link_activation(slug, None).unwrap()
        ));
    }

    #[test]
    fn reading_a_signed_frontend_allows_document_access_and_checks_revocation_before_returning() {
        let profile = tempfile::tempdir().unwrap();
        let registry = PluginRegistry::new(profile.path());
        let manifest: ModuleManifest =
            serde_json::from_str(include_str!("../../plugins/taoffice-word/module.json")).unwrap();
        let slug = manifest.slug.as_str();
        let version = manifest.version.as_str();
        registry
            .install_verified(&verified_package(&manifest))
            .unwrap();
        registry.set_enabled(slug, true).unwrap();
        std::thread::scope(|scope| {
            let (entered, ready) = mpsc::channel();
            let (finish, paused) = mpsc::channel();
            let reader = scope.spawn(|| {
                registry.read_active_frontend(slug, version, move |trusted| {
                    let bytes = trusted.read_file("frontend/index.js")?;
                    entered.send(()).unwrap();
                    paused.recv_timeout(Duration::from_secs(10)).unwrap();
                    Ok(bytes)
                })
            });
            ready.recv_timeout(Duration::from_secs(5)).unwrap();
            registry
                .with_document_access(slug, version, |_| Ok(()))
                .unwrap();
            registry.set_enabled(slug, false).unwrap();
            finish.send(()).unwrap();
            assert!(matches!(
                reader.join().unwrap(),
                Err(PluginError::Disabled(_))
            ));
        });
    }
}
