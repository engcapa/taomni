use super::{LifecycleState, PluginRegistry, vault_lifecycle::lock_until};
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

const DOCUMENT_ACCESS_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct DocumentAccess {
    pub schema: u32,
    pub original: bool,
    pub drafts: bool,
}

impl PluginRegistry {
    /// File publication and the enabled module version share the lifecycle
    /// gate. The SDK renderer never owns the native destination.
    pub(crate) fn with_document_access<T>(
        &self,
        slug: &str,
        version: &str,
        operation: impl FnOnce(DocumentAccess) -> Result<T, String>,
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
        self.note_renderer_access(slug);
        let record = self
            .get(slug)
            .filter(|record| {
                record.state == LifecycleState::Enabled
                    && record.manifest.version == version
                    && record.manifest.permissions.contains("fs.readUserFile")
            })
            .ok_or("revoked: Module has no current document access")?;
        let location = crate::viewer::document_backup::declared_location(slug);
        let draft_location = crate::viewer::document_draft_store::declared_location(slug);
        let original = record.manifest.backup_paths.contains(&location)
            && (slug != "taoffice-pdf"
                || super::verify::compare_versions(version, "0.3.20")
                    .is_ok_and(|order| order.is_lt())
                || super::verify::compare_versions(version, "0.3.35")
                    .is_ok_and(|order| order.is_ge()));
        let drafts = record.manifest.backup_paths.contains(&draft_location);
        if !original && !drafts {
            return Err("revoked: Module has no current document edit permission".into());
        }
        operation(DocumentAccess {
            schema: record.manifest.data_schema_version,
            original,
            drafts,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::{ModuleManifest, verify::test_support::verified_package};
    use std::sync::mpsc;

    #[test]
    fn current_pdf_module_declares_original_and_protected_draft_access() {
        let profile = tempfile::tempdir().unwrap();
        let registry = PluginRegistry::new(profile.path().join("plugins"));
        let manifest: ModuleManifest =
            serde_json::from_str(include_str!("../../plugins/taoffice-pdf/module.json")).unwrap();
        registry
            .install_verified(&verified_package(&manifest))
            .unwrap();
        registry.set_enabled(&manifest.slug, true).unwrap();
        assert_eq!(
            registry.with_document_access(&manifest.slug, &manifest.version, Ok),
            Ok(DocumentAccess {
                schema: manifest.data_schema_version,
                original: true,
                drafts: true
            }),
        );
    }

    #[test]
    fn project_module_declares_original_and_draft_backup() {
        let profile = tempfile::tempdir().unwrap();
        let registry = PluginRegistry::new(profile.path().join("plugins"));
        let manifest: ModuleManifest =
            serde_json::from_str(include_str!("../../plugins/taoffice-project/module.json"))
                .unwrap();
        registry
            .install_verified(&verified_package(&manifest))
            .unwrap();
        registry.set_enabled(&manifest.slug, true).unwrap();
        assert_eq!(
            registry.with_document_access(&manifest.slug, &manifest.version, Ok),
            Ok(DocumentAccess {
                schema: manifest.data_schema_version,
                original: true,
                drafts: true
            })
        );
    }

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
                let access = registry.with_document_access(slug, version, Ok);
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
                Ok(DocumentAccess {
                    schema: manifest.data_schema_version,
                    original: true,
                    drafts: true
                })
            );
        });
        registry.set_enabled(slug, false).unwrap();
        assert!(
            registry
                .with_document_access(slug, version, |_| Ok(()))
                .unwrap_err()
                .starts_with("revoked:")
        );
    }
}
