//! Core-only, typed adapter to the verified Mail host. Mail has no
//! reverse Vault service, so retain its negotiated wire mode and hold a Core
//! operation permit through each call. Never accept an RPC method,
//! arbitrary payload or account route from a worker.
use super::{PluginError, PluginRegistry, RequestId, RuntimeHost, Value, cancelled};
use crate::plugin::{ModuleManifest, PluginRecord};
use serde_json::json;
use std::{
    sync::{Arc, Weak},
    time::{Duration, Instant},
};
use taomni_mail_api::{IMAP_MAILBOX_OWNER, SLUG};
use taomni_plugin_api::services::HostInstanceId;
use taomni_plugin_services::CoreOperationPermit;
use tokio_util::sync::CancellationToken;

mod agenda;
mod drafts;
mod local_calendar;
pub(crate) use agenda::Request as Agenda;
pub(crate) use drafts::Draft;

const CONTACTS: &str = "mail_search_contacts";
const MESSAGES: &str = "mail_list_cached_messages";
const FOLDERS: &str = "mail_list_cached_folders";
const BODY: &str = "mail_get_cached_body";
const MAX_WAIT: Duration = Duration::from_secs(12);

pub(crate) enum Read<'a> {
    Contacts(&'a str),
    Subjects(&'a str),
    Folders,
    Agenda(Agenda),
    Body { folder: &'a str, uid: u32 },
}

impl Read<'_> {
    fn send(
        self,
        account: &str,
        deadline: Instant,
        stop: &CancellationToken,
        run: impl FnOnce(&'static str, Value) -> Result<Value, PluginError>,
    ) -> Result<Value, PluginError> {
        match self {
            Self::Contacts(query) => run(
                CONTACTS,
                json!({"accountId":account,"query":query,"limit":9}),
            ),
            Self::Subjects(folder) => run(
                MESSAGES,
                json!({"accountId":account,"folder":folder,"limit":33,"offset":0}),
            ),
            Self::Folders => run(FOLDERS, json!({"accountId":account})),
            Self::Body { folder, uid } => {
                run(BODY, json!({"accountId":account,"folder":folder,"uid":uid}))
            }
            Self::Agenda(request) => agenda::run(request, account, deadline, stop, run),
        }
    }
}

pub(crate) struct Reader {
    registry: Weak<PluginRegistry>,
    host: Weak<RuntimeHost>,
    instance: HostInstanceId,
    manifest: ModuleManifest,
}

fn unavailable() -> PluginError {
    PluginError::HostUnavailable(SLUG.into())
}

impl Reader {
    pub(crate) fn bind(
        registry: &Arc<PluginRegistry>,
        verified: &PluginRecord,
    ) -> Result<Self, PluginError> {
        let record = registry.call_record(SLUG, IMAP_MAILBOX_OWNER)?;
        if record.manifest != verified.manifest || !supports(&record.manifest) {
            return Err(unavailable());
        }
        let host = registry.host_for(SLUG, &record)?;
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
        Ok(Self {
            registry: Arc::downgrade(registry),
            host: Arc::downgrade(&host),
            instance,
            manifest: record.manifest,
        })
    }

    fn current(&self, registry: &Arc<PluginRegistry>) -> Result<Arc<RuntimeHost>, PluginError> {
        let original = self.registry.upgrade().ok_or_else(unavailable)?;
        if !Arc::ptr_eq(&original, registry)
            || registry.call_record(SLUG, IMAP_MAILBOX_OWNER)?.manifest != self.manifest
        {
            return Err(unavailable());
        }
        let host = self.host.upgrade().ok_or_else(unavailable)?;
        if registry.active_directory(SLUG)? != host.directory
            || !registry
                .hosts
                .lock()
                .map_err(|_| unavailable())?
                .get(SLUG)
                .is_some_and(|live| Arc::ptr_eq(live, &host))
        {
            return Err(unavailable());
        }
        Ok(host)
    }

    pub(crate) fn verify(&self, registry: &Arc<PluginRegistry>) -> Result<(), PluginError> {
        let host = self.current(registry)?;
        let process = host.process.try_lock().map_err(|_| unavailable())?;
        if process.running_instance() != Some(&self.instance) {
            return Err(unavailable());
        }
        Ok(())
    }

    pub(crate) fn query(
        &self,
        registry: &Arc<PluginRegistry>,
        account: &str,
        read: Read<'_>,
        permit: &CoreOperationPermit,
        until: Instant,
        request_id: &str,
        stop: &CancellationToken,
        authorized: impl Fn() -> bool,
    ) -> Result<Value, PluginError> {
        if permit.kind() != taomni_plugin_services::OperationKind::ReadData {
            return Err(unavailable());
        }
        let deadline = until.min(Instant::now() + MAX_WAIT);
        let run = |method: &'static str, payload: Value| {
            self.invoke(
                registry,
                request_id,
                permit,
                stop,
                &authorized,
                deadline,
                method,
                payload,
            )
        };
        let owns = || run(IMAP_MAILBOX_OWNER, json!({"accountId":account}));
        if owns()? != true {
            return Err(unavailable());
        }
        let result = read.send(account, deadline, stop, run)?;
        if owns()? != true || stop.is_cancelled() || !authorized() {
            return Err(cancelled());
        }
        permit.check_current().map_err(|_| cancelled())?;
        self.verify(registry)?;
        Ok(result)
    }

    fn invoke(
        &self,
        registry: &Arc<PluginRegistry>,
        request_id: &str,
        permit: &CoreOperationPermit,
        stop: &CancellationToken,
        authorized: &impl Fn() -> bool,
        deadline: Instant,
        method: &str,
        payload: Value,
    ) -> Result<Value, PluginError> {
        let host = self.current(registry)?;
        let pending = registry.begin_call(SLUG, request_id)?;
        // A unique wire ID per call permits multiple bounded reads under a
        // single cancellable decision, even for legacy request-ID mode.
        let wire = RequestId::from(uuid::Uuid::new_v4().to_string());
        pending.attach(&host, wire.clone());
        loop {
            if pending.cancelled()
                || stop.is_cancelled()
                || Instant::now() >= deadline
                || !authorized()
            {
                return Err(cancelled());
            }
            permit.check_current().map_err(|_| cancelled())?;
            if let Ok(mut process) = host.process.try_lock() {
                if process.running_instance() != Some(&self.instance)
                    || pending.cancelled()
                    || stop.is_cancelled()
                {
                    return Err(cancelled());
                }
                return process
                    .invoke_identified_until(wire, method, Some(payload), Some(deadline))
                    .map_err(|_| unavailable());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

#[cfg(windows)]
const HOST: &str = "taomni-plugin-mail.exe";
#[cfg(not(windows))]
const HOST: &str = "taomni-plugin-mail";

// The signed manifest must explicitly support the existing local-only data
// APIs. Review changes in the command surface before widening this version.
pub(crate) fn supports(manifest: &ModuleManifest) -> bool {
    crate::plugin::migration_mail::validate_manifest(manifest).is_ok()
        && manifest.slug == SLUG
        && manifest.id == "taomni-plugin-mail"
        && matches!(
            manifest.version.as_str(),
            "0.1.61"
                | taomni_mail_api::local_calendar::INITIAL_VERSION
                | taomni_mail_api::local_calendar::VERSION
        )
        && manifest.core_api_version == "1"
        && manifest.min_core_version.is_none()
        && manifest.status == crate::plugin::PluginStatus::Stable
        && !manifest.removal_candidate
        && manifest
            .platforms
            .contains(crate::plugin::current_platform())
        && manifest.entry.host.as_deref() == Some(HOST)
        && manifest.entry.frontend.as_deref() == Some("frontend/index.js")
        && manifest.entry.protocol == 1
        && manifest.permissions.len() == 1
        && manifest.permissions.contains("fs.dataDir")
        && manifest.vault_fixed_keys.is_empty()
        && [
            IMAP_MAILBOX_OWNER,
            CONTACTS,
            MESSAGES,
            FOLDERS,
            BODY,
            taomni_mail_api::CALDAV_AGENDA,
        ]
        .into_iter()
        .all(|name| manifest.commands.contains(name))
}
