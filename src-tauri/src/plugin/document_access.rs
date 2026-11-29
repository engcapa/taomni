use super::{LifecycleState, PluginRegistry, vault_lifecycle::lock_until};
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

const DOCUMENT_ACCESS_TIMEOUT: Duration = Duration::from_secs(5);

impl PluginRegistry {
    /// File publication and the enabled module version share the lifecycle
    /// gate. The SDK renderer never owns the native destination.
    pub(crate) fn with_document_access<T>(
        &self,
        slug: &str,
        version: &str,
        operation: impl FnOnce(u32, bool) -> Result<T, String>,
    ) -> Result<T, String> {
        // Frontend activation and document discovery can arrive at startup together.
        let _lifecycle = lock_until(
            &self.lifecycle,
            Instant::now() + DOCUMENT_ACCESS_TIMEOUT,
            "Module lifecycle",
        )
        .map_err(|error| format!("busy: {error}"))?;
        if self.shutting_down.load(Ordering::Acquire)
            || self.quiescence.load(Ordering::Acquire) != 0
        {
            return Err("revoked: Module operations are suspended".into());
        }
        let location = crate::viewer::document_backup::declared_location(slug);
        let record = self
            .get(slug)
            .filter(|record| {
                record.state == LifecycleState::Enabled
                    && record.manifest.version == version
                    && record.manifest.permissions.contains("fs.readUserFile")
                    && record.manifest.backup_paths.contains(&location)
            })
            .ok_or("revoked: Module has no current document write permission")?;
        let draft_location = crate::viewer::document_draft_store::declared_location(slug);
        operation(
            record.manifest.data_schema_version,
            record.manifest.backup_paths.contains(&draft_location),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::{ModuleManifest, verify::test_support::verified_package};
    use std::sync::mpsc;

    #[test]
    fn document_operations_wait_for_startup_and_recheck_module_state() {
        let profile = tempfile::tempdir().unwrap();
        let registry = PluginRegistry::new(profile.path().join("plugins"));
        let manifest: ModuleManifest =
            serde_json::from_str(include_str!("../../plugins/taoffice-word/module.json")).unwrap();
        let slug = manifest.slug.as_str();
        let version = manifest.version.as_str();
        registry
            .install_verified(&verified_package(&manifest))
            .unwrap();
        registry.set_enabled(slug, true).unwrap();

        std::thread::scope(|scope| {
            let held = registry.lifecycle.lock().unwrap();
            let (started, ready) = mpsc::channel();
            let (settled, result) = mpsc::channel();
            let registry = &registry;
            let worker = scope.spawn(move || {
                started.send(()).unwrap();
                let access = registry
                    .with_document_access(slug, version, |schema, drafts| Ok((schema, drafts)));
                settled.send(access).unwrap();
            });
            ready.recv().unwrap();
            assert_eq!(
                result.recv_timeout(Duration::from_millis(75)),
                Err(mpsc::RecvTimeoutError::Timeout)
            );
            drop(held);
            worker.join().unwrap();
            assert_eq!(
                result.recv().unwrap(),
                Ok((manifest.data_schema_version, true))
            );
        });
        registry.set_enabled(slug, false).unwrap();
        assert!(
            registry
                .with_document_access(slug, version, |_, _| Ok(()))
                .unwrap_err()
                .starts_with("revoked:")
        );
    }
}
