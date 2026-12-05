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
        for slug in &selected {
            records.insert(slug.clone(), self.read_record(&self.root.join(slug), slug));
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
        for slug in selected {
            pending.remove(&slug);
        }
    }

    pub(super) fn read_record(&self, path: &Path, slug: &str) -> PluginRecord {
        let data_retained = fs::symlink_metadata(path.join("data"))
            .is_ok_and(|metadata| metadata.is_dir() && !data_contract::is_link(&metadata));
        match self.read_manifest(path, slug) {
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
}
