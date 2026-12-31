//! One Core-owned local read. The installed Calculator uses the legacy
//! request-ID wire and has no reverse services. Hold a ReadData permit across
//! the call without lending any plugin identity or privilege to the renderer.
use super::{PluginError, PluginRegistry, RequestId, RuntimeHost, Value, cancelled};
use crate::plugin::{
    FrontendPin, ModuleManifest, PluginKind, PluginRecord, PluginStatus, SnapshotMode,
    current_platform, verify::InstalledTrust,
};
use chrono::{NaiveDate, Utc};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    sync::{Arc, Weak},
    time::{Duration, Instant},
};
use taomni_plugin_api::services::HostInstanceId;
use taomni_plugin_services::{CoreOperationPermit, OperationKind};
use tokio_util::sync::CancellationToken;

pub(crate) const SLUG: &str = "calculator";
pub(crate) const ID: &str = "taomni-plugin-calculator";
pub(crate) const VERSION: &str = "0.1.1";
pub(crate) const COMMAND: &str = "calculator/rates/read";
pub(crate) const PERMISSION: &str = "fs.dataDir";
pub(crate) const OPERATION: OperationKind = OperationKind::ReadData;
const RENDERER: &str = "frontend/index.js";
#[cfg(windows)]
const HOST: &str = "taomni-plugin-calculator.exe";
#[cfg(not(windows))]
const HOST: &str = ID;

pub(crate) fn supports(m: &ModuleManifest) -> bool {
    m.slug == SLUG
        && m.id == ID
        && m.version == VERSION
        && m.core_api_version == "1"
        && m.min_core_version.is_none()
        && m.kind == PluginKind::Collaboration
        && m.status == PluginStatus::Stable
        && m.snapshot == SnapshotMode::File
        && !m.removal_candidate
        && m.platforms.contains(current_platform())
        && m.entry.host.as_deref() == Some(HOST)
        && m.entry.frontend.as_deref() == Some(RENDERER)
        && m.entry.protocol == 1
        && m.tabs.len() == 1
        && m.tabs[0].kind == "calculator"
        && m.backup_paths
            == [
                "plugins/calculator/data/preferences.json",
                "plugins/calculator/data/rates.json",
                "plugins/calculator/data/network.json",
            ]
        && m.permissions.len() == 2
        && m.permissions.contains(PERMISSION)
        && m.permissions.contains("network.egress")
        && m.vault_fixed_keys.is_empty()
        && m.commands.len() == 4
        && [
            "calculator/preferences/read",
            "calculator/preferences/write",
            "calculator/rates/accept",
            COMMAND,
        ]
        .iter()
        .all(|c| m.commands.contains(*c))
        && m.legacy_tables.is_empty()
        && m.data_schema_version == 1
        && m.data_dir == "plugins/calculator"
        && m.document.is_none()
}

fn unavailable() -> PluginError {
    PluginError::HostUnavailable(SLUG.into())
}

#[derive(PartialEq, Eq)]
pub(crate) enum Summary {
    Unavailable,
    Stored { date: String, currencies: u8 },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    schema: u8,
    date: String,
    base: String,
    rates: BTreeMap<String, String>,
}

// Independently validate the released legacy response. The rates stay inside
// this function and never enter a Fleet projection, audit row or error.
fn project(value: Value, today: NaiveDate) -> Result<Summary, PluginError> {
    if value.is_null() {
        // An absent file and an unusable snapshot share the same module reply.
        return Ok(Summary::Unavailable);
    }
    let data: Snapshot = serde_json::from_value(value).map_err(|_| unavailable())?;
    let date = NaiveDate::parse_from_str(&data.date, "%Y-%m-%d").map_err(|_| unavailable())?;
    let valid = |s: &str| {
        let digits = |d: &str| (1..=12).contains(&d.len()) && d.bytes().all(|b| b.is_ascii_digit());
        let well_formed = match s.split_once('.') {
            Some((a, b)) => digits(a) && digits(b),
            None => digits(s),
        };
        well_formed && s.bytes().any(|b| matches!(b, b'1'..=b'9'))
    };
    if data.schema != 1
        || data.base != "EUR"
        || data.date.as_str() < "2026-11-30"
        || date.format("%Y-%m-%d").to_string() != data.date
        || date > today
        || !(2..=64).contains(&data.rates.len())
        || !data.rates.contains_key("USD")
        || data.rates.get("EUR").map(String::as_str) != Some("1")
        || data.rates.iter().any(|(key, rate)| {
            key.len() != 3 || !key.bytes().all(|b| b.is_ascii_uppercase()) || !valid(rate)
        })
    {
        return Err(unavailable());
    }
    Ok(Summary::Stored {
        date: data.date,
        currencies: data.rates.len() as u8,
    })
}

pub(crate) struct Reader {
    registry: Weak<PluginRegistry>,
    host: Weak<RuntimeHost>,
    package: FrontendPin,
    instance: HostInstanceId,
    manifest: ModuleManifest,
}

impl Reader {
    pub(crate) fn bind(
        registry: &Arc<PluginRegistry>,
        record: &PluginRecord,
        authorized: impl Fn() -> bool,
    ) -> Result<Self, PluginError> {
        if record.reason.is_some()
            || !supports(&record.manifest)
            || registry.call_record(SLUG, COMMAND)?.manifest != record.manifest
            || !authorized()
        {
            return Err(unavailable());
        }
        // Tie even a same-version reinstall to the original signed package.
        let package = registry.pin_frontend(SLUG, VERSION, &[RENDERER])?;
        if !authorized() {
            return Err(cancelled());
        }
        let host = registry.host_for(SLUG, record)?;
        if host.manifest != record.manifest || !authorized() {
            return Err(unavailable());
        }
        let instance = host
            .process
            .try_lock()
            .map_err(|_| unavailable())?
            .running_instance()
            .cloned()
            .ok_or_else(unavailable)?;
        let reader = Self {
            registry: Arc::downgrade(registry),
            host: Arc::downgrade(&host),
            package,
            instance,
            manifest: record.manifest.clone(),
        };
        reader.reverify(registry)?;
        Ok(reader)
    }

    fn current(&self, registry: &Arc<PluginRegistry>) -> Result<Arc<RuntimeHost>, PluginError> {
        let host = self.host.upgrade().ok_or_else(unavailable)?;
        if !Weak::ptr_eq(&self.registry, &Arc::downgrade(registry))
            || registry.call_record(SLUG, COMMAND)?.manifest != self.manifest
            || registry.active_directory(SLUG)? != host.directory
            || !registry
                .hosts
                .lock()
                .map_err(|_| unavailable())?
                .get(SLUG)
                .is_some_and(|active| Arc::ptr_eq(active, &host))
            || registry
                .shutting_down
                .load(std::sync::atomic::Ordering::Acquire)
            || registry
                .quiescence
                .load(std::sync::atomic::Ordering::Acquire)
                != 0
        {
            return Err(unavailable());
        }
        Ok(host)
    }

    pub(crate) fn reverify(&self, registry: &Arc<PluginRegistry>) -> Result<(), PluginError> {
        let host = self.current(registry)?;
        // Check all installed bytes, not only the JSON or the signed version.
        // Do this outside the lifecycle lock and outside the Fleet writer.
        let verified = InstalledTrust::verify(&host.directory, current_platform())?;
        let same = registry.with_active_package(SLUG, VERSION, |active| {
            Ok(active.same_payload(&verified) && active.manifest() == &self.manifest)
        })?;
        if !same {
            return Err(unavailable());
        }
        self.with_current(registry, || ())
    }

    /// Only for final publication or a short preflight. The callback must
    /// neither reenter the registry nor start work or wait for a DB writer.
    pub(crate) fn with_current<T>(
        &self,
        registry: &Arc<PluginRegistry>,
        publish: impl FnOnce() -> T,
    ) -> Result<T, PluginError> {
        let host = self.current(registry)?;
        registry.with_pinned_frontend(&self.package, SLUG, VERSION, || {
            let process = host.process.try_lock().map_err(|_| unavailable())?;
            if process.running_instance() != Some(&self.instance) {
                return Err(unavailable());
            }
            Ok(publish())
        })?
    }

    pub(crate) fn read(
        &self,
        registry: &Arc<PluginRegistry>,
        permit: &CoreOperationPermit,
        request_id: &str,
        stop: &CancellationToken,
        deadline: Instant,
        live: impl Fn() -> bool,
    ) -> Result<Summary, PluginError> {
        if permit.kind() != OPERATION || !live() || stop.is_cancelled() {
            return Err(cancelled());
        }
        permit.check_current().map_err(|_| cancelled())?;
        self.reverify(registry)?;
        let host = self.current(registry)?;
        let pending = registry.begin_call(SLUG, request_id)?;
        let wire = RequestId::from(uuid::Uuid::new_v4().to_string());
        pending.attach(&host, wire.clone());
        let active = || {
            !pending.cancelled()
                && !stop.is_cancelled()
                && Instant::now() < deadline
                && permit.check_current().is_ok()
                && live()
        };
        let result = loop {
            if !active() {
                return Err(cancelled());
            }
            if let Ok(mut process) = host.process.try_lock() {
                if process.running_instance() != Some(&self.instance) || !active() {
                    return Err(cancelled());
                }
                // No caller-supplied method, input, URL, path or rate data.
                break process
                    .invoke_identified_until(wire, COMMAND, None, Some(deadline))
                    .map_err(|_| unavailable())?;
            }
            std::thread::sleep(Duration::from_millis(8));
        };
        if !active() {
            return Err(cancelled());
        }
        let summary = project(result, Utc::now().date_naive())?;
        self.reverify(registry)?;
        if !active() {
            return Err(cancelled());
        }
        Ok(summary)
    }
}

#[cfg(test)]
#[path = "agent_rates_tests.rs"]
mod tests;
