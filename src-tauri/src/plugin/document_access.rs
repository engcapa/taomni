use super::{LifecycleState, PluginRegistry};
use std::sync::atomic::Ordering;

impl PluginRegistry {
    /// File publication and the enabled module version share the lifecycle
    /// gate. The SDK renderer never owns the native destination.
    pub(crate) fn with_document_access<T>(
        &self,
        slug: &str,
        version: &str,
        operation: impl FnOnce(u32) -> Result<T, String>,
    ) -> Result<T, String> {
        let _lifecycle = self
            .lifecycle
            .try_lock()
            .map_err(|_| "busy: Module lifecycle is changing")?;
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
        operation(record.manifest.data_schema_version)
    }
}
