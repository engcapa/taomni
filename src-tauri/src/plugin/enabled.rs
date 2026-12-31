//! Registry publication shared by the settings switch and a reviewed owner
//! action. No reader can see a transient enable if persistence fails.
use super::{
    LifecycleState, PluginError, PluginRecord, PluginRegistry, frontend, verify::InstalledTrust,
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, RwLockWriteGuard},
};

struct Renderer<'a> {
    cache: RwLockWriteGuard<'a, frontend::TrustCache>,
    directory: PathBuf,
    trust: Arc<frontend::PackageTrust>,
}

pub(super) struct Transition<'a> {
    records: RwLockWriteGuard<'a, HashMap<String, PluginRecord>>,
    record: PluginRecord,
    renderer: Option<Renderer<'a>>,
}

impl PluginRegistry {
    /// Caller holds the registry lifecycle gate and cross-process mutation lock.
    /// The record and verified package must come from this exact transaction.
    pub(super) fn enabled_transition(
        &self,
        original: &PluginRecord,
        enabled: bool,
        verified: Option<(PathBuf, InstalledTrust)>,
    ) -> Result<Transition<'_>, PluginError> {
        let unavailable = || PluginError::HostUnavailable(original.manifest.slug.clone());
        let records = self.records.write().map_err(|_| unavailable())?;
        let mut record = records
            .get(&original.manifest.slug)
            .cloned()
            .ok_or_else(unavailable)?;
        if record.manifest != original.manifest
            || record.state != original.state
            || record.reason.is_some()
            || record.state == LifecycleState::Uninstalled
            || enabled != verified.is_some()
        {
            return Err(unavailable());
        }
        record.state = if enabled {
            LifecycleState::Enabled
        } else {
            LifecycleState::Disabled
        };
        let renderer = match verified {
            Some((_, trust)) if trust.manifest() != &record.manifest => return Err(unavailable()),
            Some((directory, trust)) if trust.manifest().entry.frontend.is_some() => {
                Some(Renderer {
                    cache: self.frontend_trust.write().map_err(|_| unavailable())?,
                    directory,
                    trust: Arc::new(frontend::PackageTrust::from_installed(trust)),
                })
            }
            _ => None,
        };
        Ok(Transition {
            records,
            record,
            renderer,
        })
    }
}

impl Transition<'_> {
    /// No registry calls from persist. The reviewed path has already prepared
    /// and synced its temporary file and holds final authorization for rename.
    pub(super) fn publish(
        mut self,
        persist: impl FnOnce() -> Result<(), PluginError>,
    ) -> Result<PluginRecord, PluginError> {
        persist()?;
        if let Some(mut renderer) = self.renderer {
            renderer.cache.insert(renderer.directory, renderer.trust);
        }
        self.records
            .insert(self.record.manifest.slug.clone(), self.record.clone());
        Ok(self.record.with_current_rollback())
    }
}
