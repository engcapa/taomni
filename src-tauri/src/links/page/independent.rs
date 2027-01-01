//! Independent proxy configuration belongs to one identity. Only Core can
//! open its local record. Publication happens by atomically committing the
//! random binding in local-policy-v1.json after the record is durable.
use super::{
    AppState, DENIED, SLUG, STALE, Value,
    application::{self, Snapshot},
    json,
};
use crate::{
    plugin::data_contract::{PluginDataRoot, is_link, open_regular},
    proxy::{self, AppProxyConfig, editor::Planned},
    vault::Vault,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

const LOCAL: &str = "proxy-local-v1";
const PRESENT: &str = "configured";
const LIMIT: usize = 64 * 1024;
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    config: AppProxyConfig,
    password: String,
}

impl Drop for Record {
    fn drop(&mut self) {
        self.password.zeroize();
        self.config.username.zeroize();
        self.config.session_id.zeroize();
    }
}

impl Record {
    pub(super) fn editor_base(&self) -> AppProxyConfig {
        AppProxyConfig {
            enabled: true,
            password_ref: if self.password.is_empty() {
                String::new()
            } else {
                PRESENT.into()
            },
            ..self.config.clone()
        }
    }

    pub(super) fn apply(&self, planned: Planned) -> Result<Self> {
        let mut config = planned.config;
        if !config.enabled {
            return Err(DENIED);
        }
        let password = match config.mode.as_str() {
            "manual" => {
                config.session_id.clear();
                if let Some(secret) = planned.secret {
                    if config.password_ref != format!("vault:{}", secret.id) {
                        return Err(STALE);
                    }
                    secret.value.as_str().to_owned()
                } else if config.password_ref == PRESENT && !self.password.is_empty() {
                    self.password.clone()
                } else if config.password_ref.is_empty() {
                    String::new()
                } else {
                    return Err(STALE);
                }
            }
            "session" if !config.session_id.is_empty() => {
                // A manual draft can never override credentials on a shared session.
                config = AppProxyConfig {
                    enabled: true,
                    mode: "session".into(),
                    session_id: config.session_id,
                    ..Default::default()
                };
                String::new()
            }
            _ => return Err(DENIED),
        };
        config.password_ref.clear();
        Ok(Self { config, password })
    }

    pub(super) fn resolve(&self, state: &AppState, key: Key) -> Result<Snapshot> {
        let active = application::expand(state, &self.config).map_err(|_| STALE)?;
        let stamp = || {
            if active.password_ref.is_empty() {
                Ok(Vec::new())
            } else {
                state
                    .core
                    .vault
                    .proxy_revision(&active.password_ref)
                    .map_err(|_| STALE)
            }
        };
        let before = stamp()?;
        let mut endpoint = proxy::resolve_strict_with_db(&active, None, Some(&state.core.vault))
            .map_err(|_| STALE)?
            .ok_or(STALE)?;
        if self.config.mode == "manual" {
            endpoint.password = self.password.clone();
        }
        if before != stamp()? {
            return Err(STALE);
        }
        // A fresh binding covers password replacements without hashing passwords.
        let mut hash = Sha256::new();
        hash.update(key.binding.as_bytes());
        hash.update(application::revision(&self.config, &active, &before));
        let mut result = Snapshot::resolved(hex::encode(hash.finalize()), Some(endpoint), None)
            .map_err(|_| DENIED)?;
        result.value["identityId"] = json!(key.identity);
        result.value["session"] = json!(self.config.mode == "session");
        Ok(result)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Key {
    pub identity: Uuid,
    pub binding: Uuid,
}

impl Key {
    fn name(&self) -> String {
        format!("{}.{}.sealed", self.identity, self.binding)
    }

    fn parse(name: &str) -> Option<Self> {
        let (identity, binding) = name.strip_suffix(".sealed")?.split_once('.')?;
        let value = Self {
            identity: identity.parse().ok()?,
            binding: binding.parse().ok()?,
        };
        (!value.identity.is_nil() && value.binding.get_version_num() == 4 && value.name() == name)
            .then_some(value)
    }

    fn open(self, vault: &Vault, root: &Path) -> Result<Record> {
        let mut bytes = Vec::new();
        open_regular(&root.join(self.name()))
            .map_err(|_| STALE)?
            .take((LIMIT + 1) as u64)
            .read_to_end(&mut bytes)
            .map_err(|_| STALE)?;
        if bytes.len() > LIMIT {
            return Err(STALE);
        }
        let raw = vault
            .open_browser_proxy(self.identity, self.binding, &bytes)
            .map_err(|_| STALE)?;
        let record: Record = serde_json::from_slice(&raw).map_err(|_| STALE)?;
        if !record.config.enabled
            || !record.config.password_ref.is_empty()
            || !matches!(record.config.mode.as_str(), "manual" | "session")
            || record.config.mode == "session" && !record.password.is_empty()
        {
            return Err(STALE);
        }
        Ok(record)
    }

    pub(super) fn read(self, state: &AppState) -> Result<Record> {
        self.open(&state.core.vault, &folder(state, false)?.ok_or(STALE)?)
    }

    pub(super) fn publish(self, state: &AppState, record: &Record) -> Result<()> {
        let root = folder(state, true)?.ok_or(STALE)?;
        self.write(&state.core.vault, &root, record)
    }

    fn write(self, vault: &Vault, root: &Path, record: &Record) -> Result<()> {
        let raw = Zeroizing::new(serde_json::to_vec(record).map_err(|_| DENIED)?);
        let sealed = vault
            .seal_browser_proxy(self.identity, self.binding, &raw)
            .map_err(|_| DENIED)?;
        if sealed.len() > LIMIT {
            return Err(DENIED);
        }
        let mut file = tempfile::NamedTempFile::new_in(root).map_err(|_| DENIED)?;
        file.write_all(&sealed).map_err(|_| DENIED)?;
        file.as_file().sync_all().map_err(|_| DENIED)?;
        file.persist_noclobber(root.join(self.name()))
            .map_err(|_| DENIED)?;
        #[cfg(unix)]
        fs::File::open(root)
            .and_then(|f| f.sync_all())
            .map_err(|_| DENIED)?;
        Ok(())
    }
}

fn folder(state: &AppState, create: bool) -> Result<Option<PathBuf>> {
    let root = PluginDataRoot::open(state.plugins.root(), SLUG)
        .map_err(|_| DENIED)?
        .data;
    let path = root.join(LOCAL);
    if create && !path.try_exists().map_err(|_| DENIED)? {
        fs::create_dir(&path).map_err(|_| DENIED)?;
    }
    match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Ok(info) if info.is_dir() && !is_link(&info) => Ok(Some(path)),
        _ => Err(DENIED),
    }
}

fn keys(root: &Path) -> Result<Vec<Key>> {
    let mut found = Vec::new();
    for (i, entry) in root.read_dir().map_err(|_| STALE)?.enumerate() {
        if i >= 512 {
            return Err(STALE);
        }
        let name = entry.map_err(|_| STALE)?.file_name();
        if let Some(key) = name.to_str().and_then(Key::parse) {
            if found.len() >= 256 {
                return Err(STALE);
            }
            found.push(key);
        }
    }
    Ok(found)
}

pub(super) fn projections(state: &AppState) -> Result<Value> {
    let mut result = json!({});
    if let Some(root) = folder(state, false)? {
        for key in keys(&root)? {
            if let Ok(snapshot) = key
                .open(&state.core.vault, &root)
                .and_then(|entry| entry.resolve(state, key))
            {
                result[key.binding.to_string()] = snapshot.value.clone();
            }
        }
    }
    Ok(result)
}

/// Called with the publication barrier held before the referenced row changes.
/// A failed read excludes that binding until the next authenticated snapshot.
pub(super) fn affected(
    state: &AppState,
    selected: impl Fn(&AppProxyConfig) -> bool,
) -> Result<Vec<Uuid>> {
    let mut output = Vec::new();
    if let Some(root) = folder(state, false)? {
        for key in keys(&root)? {
            let suspend = key
                .open(&state.core.vault, &root)
                .map(|record| record.config.mode == "session" && selected(&record.config))
                .unwrap_or(true);
            if suspend {
                output.push(key.binding);
            }
        }
    }
    Ok(output)
}

/// Retire only authenticated names from the committed identity. A transport
/// error during publication is ambiguous. In that case wait for a fresh
/// readback instead of deleting a potentially active record.
pub(crate) fn collect(state: &AppState, receipt: &Value) -> Result<()> {
    let Some(root) = folder(state, false)? else {
        return Ok(());
    };
    let settings = receipt
        .get("settings")
        .filter(|v| v["profile"]["identities"].is_array())
        .ok_or(STALE)?;
    let active = settings
        .get("bindings")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let active: std::collections::BTreeMap<Uuid, Uuid> =
        serde_json::from_value(active).map_err(|_| STALE)?;
    for key in keys(&root)? {
        if active.get(&key.identity) != Some(&key.binding) {
            let path = root.join(key.name());
            drop(open_regular(&path).map_err(|_| STALE)?);
            fs::remove_file(path).map_err(|_| STALE)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
