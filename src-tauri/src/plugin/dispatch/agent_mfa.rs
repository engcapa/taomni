//! One operation-scoped, identity-pinned answer. The command is internal
//! to the SSH broker. Never use the bulk authenticator or initialize a store.
use super::{OperationKind, PluginError, PluginRegistry, RequestId, RuntimeHost, cancelled};
use crate::plugin::{ModuleManifest, current_platform, verify::verify_installed};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Weak},
    time::Instant,
};
use taomni_mfa_api::{
    SSH_TOTP_METHOD,
    ssh_authentication::{Binding, Recipient},
};
use taomni_plugin_api::services::HostInstanceId;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

const SLUG: &str = "mfa";
pub(crate) const VERSION: &str = "0.1.4";

fn unavailable() -> PluginError {
    PluginError::HostUnavailable(SLUG.into())
}

fn supported(m: &ModuleManifest) -> bool {
    crate::plugin::migration_commit::validate_manifest(m).is_ok()
        && m.version == VERSION
        && m.status == crate::plugin::PluginStatus::Stable
        && !m.removal_candidate
        && m.entry.host.as_deref() == Some("taomni-plugin-mfa")
        && m.entry.protocol == 1
        && m.entry.frontend.as_deref() == Some("frontend/index.js")
        && m.permissions.len() == 2
        && m.permissions.contains("capture.screen")
        && m.commands.contains(SSH_TOTP_METHOD)
        && m.platforms.contains(current_platform())
        && m.tabs.is_empty()
        && m.document.is_none()
}

pub(crate) struct Broker {
    registry: Weak<PluginRegistry>,
    profile: PathBuf,
    host: Weak<RuntimeHost>,
    instance: HostInstanceId,
    manifest: ModuleManifest,
}

fn owned(profile: &Path) -> Result<(), PluginError> {
    if !crate::mfa::ownership::uses_module_data(profile).map_err(|_| unavailable())? {
        return Err(unavailable());
    }
    Ok(())
}

impl Broker {
    pub(crate) fn bind(
        registry: &Arc<PluginRegistry>,
        profile: &Path,
    ) -> Result<Self, PluginError> {
        let record = registry.call_record(SLUG, SSH_TOTP_METHOD)?;
        if !supported(&record.manifest) || registry.root() != profile.join("plugins") {
            return Err(unavailable());
        }
        owned(profile)?;
        let host = registry.host_for(SLUG, &record)?;
        let instance = host
            .process
            .try_lock()
            .map_err(|_| unavailable())?
            .running_instance()
            .cloned()
            .ok_or_else(unavailable)?;
        let original = Self {
            registry: Arc::downgrade(registry),
            profile: profile.into(),
            host: Arc::downgrade(&host),
            instance,
            manifest: record.manifest,
        };
        original.recheck()?;
        Ok(original)
    }

    fn current(&self) -> Result<(Arc<PluginRegistry>, Arc<RuntimeHost>), PluginError> {
        let registry = self.registry.upgrade().ok_or_else(unavailable)?;
        let host = self.host.upgrade().ok_or_else(unavailable)?;
        if registry.call_record(SLUG, SSH_TOTP_METHOD)?.manifest != self.manifest
            || registry.active_directory(SLUG)? != host.directory
            || self.manifest != host.manifest
            || !registry
                .hosts
                .lock()
                .map_err(|_| unavailable())?
                .get(SLUG)
                .is_some_and(|h| Arc::ptr_eq(h, &host))
        {
            return Err(unavailable());
        }
        Ok((registry, host))
    }

    pub(crate) fn recheck(&self) -> Result<(), PluginError> {
        let (registry, host) = self.current()?;
        owned(&self.profile)?;
        if verify_installed(&host.directory, current_platform())? != self.manifest {
            return Err(unavailable());
        }
        let _lifecycle = registry.lifecycle.try_lock().map_err(|_| unavailable())?;
        self.current()?;
        let process = host.process.try_lock().map_err(|_| unavailable())?;
        if process.running_instance() != Some(&self.instance) {
            return Err(unavailable());
        }
        Ok(())
    }

    pub(crate) fn issue(
        &self,
        binding: Binding,
        deadline: Instant,
        stop: &CancellationToken,
        authorized: impl Fn() -> bool,
    ) -> Result<Zeroizing<String>, PluginError> {
        self.recheck()?;
        let (registry, host) = self.current()?;
        let id = uuid::Uuid::new_v4().to_string();
        let pending = registry.begin_call(SLUG, &id)?;
        let identity = host
            .identity
            .read()
            .map_err(|_| unavailable())?
            .clone()
            .ok_or_else(unavailable)?;
        let stale = || stop.is_cancelled() || Instant::now() >= deadline || pending.cancelled();
        if identity.instance() != &self.instance || stale() || !authorized() {
            return Err(cancelled());
        }
        let permit = registry.services.as_ref().ok_or_else(unavailable)?.admit(
            &identity,
            OperationKind::WriteData,
            deadline,
            &stale,
        )?;
        pending.attach(
            &host,
            RequestId::from(format!(
                "core/{}/{}",
                permit.context().host_instance,
                permit.context().operation
            )),
        );
        let now = || chrono::Utc::now().timestamp_millis();
        let (recipient, request) = Recipient::create(binding, now()).ok_or_else(unavailable)?;
        self.current()?;
        let result = {
            let mut process = host.process.try_lock().map_err(|_| unavailable())?;
            if process.running_instance() != Some(&self.instance) || stale() || !authorized() {
                return Err(cancelled());
            }
            process
                .invoke_with_operation(permit, SSH_TOTP_METHOD, Some(request))
                .map_err(|_| unavailable())?
        };
        // A timeout or an ambiguous transport outcome never starts a retry.
        self.recheck()?;
        if stale() || !authorized() {
            return Err(cancelled());
        }
        recipient
            .open(
                serde_json::from_value(result).map_err(|_| unavailable())?,
                now(),
            )
            .ok_or_else(unavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r746_only_the_declared_module_contract_is_supported_and_unscoped_calls_fail_early() {
        let mut m: ModuleManifest =
            serde_json::from_str(include_str!("../../../plugins/mfa/module.json")).unwrap();
        assert!(supported(&m));
        m.version = "0.1.3".into();
        assert!(!supported(&m));
        m.version = VERSION.into();
        m.permissions.insert("fs.dataDir".into());
        assert!(!supported(&m));
        m.permissions.remove("fs.dataDir");
        m.commands.remove(SSH_TOTP_METHOD);
        assert!(!supported(&m));
        let dir = tempfile::tempdir().unwrap();
        let registry = PluginRegistry::new(dir.path().join("plugins"));
        assert!(matches!(
            registry.invoke(SLUG, SSH_TOTP_METHOD, serde_json::Value::Null),
            Err(PluginError::CommandDenied { .. })
        ));
    }
}
