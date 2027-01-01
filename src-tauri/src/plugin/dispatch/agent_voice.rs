//! Private one-shot speech. The only non-PCM request is a fixed model
//! selection or a bound one-use local route. Never rebind after review.
use super::{PluginError, PluginRegistry, RequestId, RuntimeHost, cancelled};
use crate::plugin::{ModuleManifest, PluginRecord, current_platform, verify::verify_installed};
use std::{
    sync::{Arc, Weak},
    time::Instant,
};
use taomni_local_voice_api::{COMMANDS, Mode, ModelSelection, PREPARE, SLUG, START, Start};
use taomni_plugin_api::services::HostInstanceId;
use taomni_plugin_stream::routed_tcp::Endpoint;
use tokio_util::sync::CancellationToken;

pub(crate) const VERSION: &str = "0.1.1";
#[cfg(windows)]
const HOST: &str = "taomni-plugin-ai-voice-local.exe";
#[cfg(not(windows))]
const HOST: &str = "taomni-plugin-ai-voice-local";

pub(crate) fn supports(m: &ModuleManifest) -> bool {
    m.slug == SLUG
        && m.id == "taomni-plugin-ai-voice-local"
        && m.version == VERSION
        && m.core_api_version == "1"
        && m.min_core_version.is_none()
        && m.kind == crate::plugin::PluginKind::Media
        && m.status == crate::plugin::PluginStatus::Stable
        && m.snapshot == crate::plugin::SnapshotMode::File
        && !m.removal_candidate
        && m.platforms.contains(current_platform())
        && m.entry.host.as_deref() == Some(HOST)
        && m.entry.protocol == 1
        && m.entry.frontend.is_none()
        && m.tabs.is_empty()
        && m.permissions.is_empty()
        && m.vault_fixed_keys.is_empty()
        && m.commands.len() == COMMANDS.len()
        && COMMANDS.iter().all(|c| m.commands.contains(*c))
        && m.backup_paths.is_empty()
        && m.legacy_tables.is_empty()
        && m.data_schema_version == 1
        && m.data_dir == "plugins/ai-voice-local"
        && m.document.is_none()
}

fn unavailable() -> PluginError {
    PluginError::HostUnavailable(SLUG.into())
}

pub(crate) struct Reader {
    registry: Weak<PluginRegistry>,
    host: Weak<RuntimeHost>,
    instance: HostInstanceId,
    manifest: ModuleManifest,
}

impl Reader {
    pub(crate) fn bind(
        registry: &Arc<PluginRegistry>,
        record: &PluginRecord,
    ) -> Result<Self, PluginError> {
        if !supports(&record.manifest)
            || registry.call_record(SLUG, START)?.manifest != record.manifest
        {
            return Err(unavailable());
        }
        let host = registry.host_for(SLUG, record)?;
        if host.manifest != record.manifest {
            return Err(unavailable());
        }
        let instance = host
            .process
            .try_lock()
            .map_err(|_| unavailable())?
            .running_instance()
            .cloned()
            .ok_or_else(unavailable)?;
        let bound = Self {
            registry: Arc::downgrade(registry),
            host: Arc::downgrade(&host),
            instance,
            manifest: record.manifest.clone(),
        };
        bound.reverify(registry)?;
        Ok(bound)
    }

    // Cheap polling also while the original process mutex is in use.
    pub(crate) fn attached(&self, registry: &Arc<PluginRegistry>) -> Result<(), PluginError> {
        self.current(registry).map(|_| ())
    }
    fn current(&self, registry: &Arc<PluginRegistry>) -> Result<Arc<RuntimeHost>, PluginError> {
        let original = self.registry.upgrade().ok_or_else(unavailable)?;
        let host = self.host.upgrade().ok_or_else(unavailable)?;
        if !Arc::ptr_eq(registry, &original)
            || registry.call_record(SLUG, START)?.manifest != self.manifest
            || registry.active_directory(SLUG)? != host.directory
            || !registry
                .hosts
                .lock()
                .map_err(|_| unavailable())?
                .get(SLUG)
                .is_some_and(|h| Arc::ptr_eq(h, &host))
        {
            return Err(unavailable());
        }
        Ok(host)
    }

    pub(crate) fn reverify(&self, registry: &Arc<PluginRegistry>) -> Result<(), PluginError> {
        let host = self.current(registry)?;
        if verify_installed(&host.directory, current_platform())? != self.manifest {
            return Err(unavailable());
        }
        self.with_current(registry, || ())
    }

    /// Use only for short publication or instance checks. No registry
    /// reentry, blocking plugin call, model load or file operation here.
    pub(crate) fn with_current<T>(
        &self,
        registry: &Arc<PluginRegistry>,
        f: impl FnOnce() -> T,
    ) -> Result<T, PluginError> {
        let _lifecycle = registry.lifecycle.try_lock().map_err(|_| unavailable())?;
        let host = self.current(registry)?;
        let process = host.process.try_lock().map_err(|_| unavailable())?;
        if process.running_instance() != Some(&self.instance) {
            return Err(unavailable());
        }
        Ok(f())
    }

    pub(crate) fn invoke(
        &self,
        registry: &Arc<PluginRegistry>,
        id: &str,
        selection: &ModelSelection,
        channel: Option<Endpoint>,
        deadline: Instant,
        stop: &CancellationToken,
        authorized: impl Fn() -> bool,
    ) -> Result<(), PluginError> {
        if !matches!(
            selection.model_id.as_str(),
            "whisper-base" | "whisper-base-q8"
        ) || !selection.models_root.is_absolute()
            || selection.models_root != crate::models::store::models_root()
        {
            return Err(unavailable());
        }
        let (method, value) = if let Some(channel) = channel {
            (
                START,
                serde_json::to_value(Start {
                    selection: selection.clone(),
                    mode: Mode::Decode,
                    channel,
                }),
            )
        } else {
            (PREPARE, serde_json::to_value(selection))
        };
        let payload = value.map_err(|_| unavailable())?;
        let host = self.current(registry)?;
        let pending = registry.begin_call(SLUG, id)?;
        let wire = RequestId::from(uuid::Uuid::new_v4().to_string());
        pending.attach(&host, wire.clone());
        if stop.is_cancelled() || pending.cancelled() || Instant::now() >= deadline || !authorized()
        {
            return Err(cancelled());
        }
        // A concurrent microphone session always wins. The process must
        // already be running and cannot be replaced on this path.
        let mut process = host.process.try_lock().map_err(|_| unavailable())?;
        if process.running_instance() != Some(&self.instance)
            || stop.is_cancelled()
            || pending.cancelled()
            || Instant::now() >= deadline
            || !authorized()
        {
            return Err(cancelled());
        }
        let result = process
            .invoke_identified_until(wire, method, Some(payload), Some(deadline))
            .map_err(|_| unavailable())?;
        if !result.is_null()
            || stop.is_cancelled()
            || pending.cancelled()
            || process.running_instance() != Some(&self.instance)
        {
            return Err(unavailable());
        }
        Ok(())
    }
}
