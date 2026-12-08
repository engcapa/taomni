use super::*;

impl PluginRegistry {
    /// Discover installed directories at startup. Reading a name grants no permissions.
    pub(crate) fn discover(&self) -> Result<(), PluginError> {
        fs::create_dir_all(&self.root)?;
        let mut pending = self
            .undiscovered
            .lock()
            .expect("plugin discovery lock poisoned");
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let slug = entry.file_name().to_string_lossy().into_owned();
            if valid_slug(&slug) && entry.file_type()?.is_dir() {
                pending.insert(slug);
            }
        }
        Ok(())
    }

    pub(super) fn resolve_pending(&self, requested: Option<&str>) {
        let mut pending = self
            .undiscovered
            .lock()
            .expect("plugin discovery lock poisoned");
        if pending.is_empty() || requested.is_some_and(|slug| !pending.contains(slug)) {
            return;
        }
        let selected = match requested {
            Some(slug) => vec![slug.to_owned()],
            None => pending.iter().cloned().collect(),
        };
        let mut records = HashMap::new();
        let mut frontend_trust = frontend::TrustCache::new();
        for slug in &selected {
            let record = self.read_record(&self.root.join(slug), slug, &mut frontend_trust);
            records.insert(slug.clone(), record);
        }
        if let Err(error) = self.load_enabled_state(&mut records) {
            for record in records.values_mut() {
                record.state = LifecycleState::Disabled;
                record.reason = Some(error.to_string());
            }
        }
        self.records
            .write()
            .expect("plugin registry lock poisoned")
            .extend(records);
        self.frontend_trust
            .write()
            .expect("plugin asset lock poisoned")
            .extend(frontend_trust);
        for slug in selected {
            pending.remove(&slug);
        }
    }

    pub(super) fn read_record(
        &self,
        path: &Path,
        slug: &str,
        frontend_trust: &mut frontend::TrustCache,
    ) -> PluginRecord {
        let data_retained = fs::symlink_metadata(path.join("data"))
            .is_ok_and(|metadata| metadata.is_dir() && !data_contract::is_link(&metadata));
        match self.read_manifest(path, slug, frontend_trust) {
            Ok((manifest, state, pointer)) => PluginRecord {
                manifest,
                state,
                reason: None,
                data_retained,
                previous_version: pointer
                    .previous_version
                    .filter(|_| pointer.active_version.is_some()),
                rollback_until: pointer.rollback_until,
            },
            Err(error) => PluginRecord {
                manifest: placeholder_manifest(slug),
                state: LifecycleState::Disabled,
                reason: Some(error.to_string()),
                data_retained,
                previous_version: None,
                rollback_until: None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_access_resolves_only_the_requested_install_and_fails_closed() {
        let profile = tempfile::tempdir().unwrap();
        let registry = PluginRegistry::new(profile.path());
        for slug in ["first", "second"] {
            fs::create_dir(profile.path().join(slug)).unwrap();
        }
        registry.discover().unwrap();
        assert!(registry.records.read().unwrap().is_empty());
        let first = registry.get("first").unwrap();
        assert_eq!(first.state, LifecycleState::Disabled);
        assert!(first.reason.is_some());
        assert_eq!(registry.records.read().unwrap().len(), 1);
        assert!(registry.undiscovered.lock().unwrap().contains("second"));
        assert_eq!(registry.list().len(), 2);
    }

    #[test]
    fn discovery_primes_frontend_trust_and_serving_still_checks_actual_bytes() {
        let profile = tempfile::tempdir().unwrap();
        let manifest = verify::test_support::manifest();
        let registry = PluginRegistry::new(profile.path());
        registry
            .install_verified(&verify::test_support::verified_package(&manifest))
            .unwrap();
        registry.set_enabled(&manifest.slug, true).unwrap();
        let directory = registry.active_directory(&manifest.slug).unwrap();

        let reopened = PluginRegistry::new(profile.path());
        reopened.discover().unwrap();
        assert_eq!(
            reopened.get(&manifest.slug).unwrap().state,
            LifecycleState::Enabled
        );
        let discovered = reopened.frontend_trust.read().unwrap()[&directory].clone();
        let relative = "frontend/index.js";
        let installed = directory.join(relative);
        let bytes = fs::read(&installed).unwrap();
        fs::write(&installed, b"tampered").unwrap();
        assert!(
            reopened
                .frontend_asset(&manifest.slug, &manifest.version, relative)
                .is_err()
        );
        fs::write(&installed, &bytes).unwrap();
        assert_eq!(
            reopened
                .frontend_asset(&manifest.slug, &manifest.version, relative)
                .unwrap(),
            bytes
        );
        assert!(Arc::ptr_eq(
            &discovered,
            &reopened.frontend_trust.read().unwrap()[&directory]
        ));

        reopened.scan().unwrap();
        assert!(!Arc::ptr_eq(
            &discovered,
            &reopened.frontend_trust.read().unwrap()[&directory]
        ));
    }
}
