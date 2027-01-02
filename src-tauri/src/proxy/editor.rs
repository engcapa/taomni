//! IPC contracts intentionally differ from the persisted proxy document. An
//! editor can retain or replace individual fields without learning saved
//! authentication values, vault references or database row identifiers.
use super::AppProxyConfig;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
    time::{Duration, Instant},
};
use uuid::Uuid;
use zeroize::Zeroizing;
pub(crate) mod application;
pub(crate) mod commands;
pub(crate) mod writes;
const MAX: usize = 128;
const TTL: Duration = Duration::from_secs(15 * 60);
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Area {
    Application,
    // Only the trusted browser window endpoint can create this owner.
    // No generic proxy_editor_* request may deserialize it from the IPC.
    #[serde(skip_deserializing)]
    Browser,
}
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Owner {
    pub area: Area,
    pub generation: String,
    pub window: String,
}
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Endpoint {
    pub host: String,
    pub port: u16,
    pub kind: String,
    pub needs_password: bool,
}
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct View {
    pub projection_version: u8,
    pub area: Area,
    pub enabled: bool,
    pub mode: String,
    pub kind: String,
    pub host: String,
    pub port: u16,
    pub has_username: bool,
    pub has_password: bool,
    pub has_session: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_endpoint: Option<Endpoint>,
}
#[derive(Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Edit {
    pub edit_id: String,
    pub enabled: bool,
    pub mode: String,
    pub kind: String,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub username_change: Option<String>,
    #[serde(default)]
    pub password_change: Option<String>,
    #[serde(default)]
    pub session_change: Option<String>,
}
#[derive(Debug, Serialize, Clone)]
pub(crate) struct OptionRow {
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
}
struct Slot {
    token: String,
    owner: Owner,
    base: AppProxyConfig,
    expires: Instant,
    choices: BTreeMap<String, String>,
    staged: Vec<Secret>,
    saved: Option<(AppProxyConfig, String)>,
}
#[derive(Clone)]
pub(crate) struct Secret {
    pub(super) recipient: Option<[u8; 32]>,
    pub kept: Arc<std::sync::atomic::AtomicBool>,
    pub id: Uuid,
    pub token: String,
    pub value: Arc<Zeroizing<String>>,
}
pub(crate) struct Planned {
    pub config: AppProxyConfig,
    pub secret: Option<Secret>,
}
#[derive(Default)]
pub(crate) struct Book {
    application: application::Lifecycle,
    slots: VecDeque<Slot>,
}

/// Profile-local Core owner of all opaque proxy edit IDs and staged secrets.
#[derive(Clone, Default)]
pub(crate) struct BookOwner(Arc<std::sync::Mutex<Book>>);

impl BookOwner {
    pub(crate) fn lock(&self) -> std::sync::MutexGuard<'_, Book> {
        self.0.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub(crate) fn clear(&self) {
        self.lock().clear();
    }
}
pub(crate) fn state_db<T>(
    state: &crate::state::AppState,
    apply: impl FnOnce(&rusqlite::Connection) -> Result<T, String>,
) -> Result<T, String> {
    let db = state.core.db.lock().map_err(|_| "database-unavailable")?;
    apply(&db)
}

fn error() -> String {
    "proxy-editor-stale".into()
}
fn clean(s: &str, n: usize) -> bool {
    s.len() <= n && !s.chars().any(char::is_control)
}
fn endpoint(c: &AppProxyConfig) -> (&str, &str, u16) {
    (&c.kind, &c.host, c.port)
}
fn recipient(config: &AppProxyConfig) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let bytes = Zeroizing::new(
        serde_json::to_vec(&(endpoint(config), &config.username))
            .expect("validated proxy endpoint"),
    );
    Sha256::digest(&*bytes).into()
}

fn token() -> String {
    Uuid::new_v4().simple().to_string()
}
impl View {
    pub(crate) fn of(a: Area, c: &AppProxyConfig, edit_id: Option<String>) -> Self {
        Self {
            projection_version: 1,
            area: a,
            enabled: c.enabled,
            mode: if matches!(c.mode.as_str(), "manual" | "session") {
                c.mode.clone()
            } else {
                "invalid".into()
            },
            kind: if matches!(c.kind.as_str(), "http" | "socks5") {
                c.kind.clone()
            } else {
                "invalid".into()
            },
            host: safe_host(&c.host).unwrap_or_default(),
            port: c.port,
            has_username: !c.username.is_empty(),
            has_password: !c.password_ref.is_empty(),
            has_session: !c.session_id.is_empty(),
            edit_id,
            active_endpoint: None,
        }
    }
}
/// Do not echo malformed/credential-bearing legacy hosts in display metadata.
pub(super) fn safe_host(raw: &str) -> Option<String> {
    let h = raw.trim();
    if h.is_empty() {
        return Some(String::new());
    }
    if !clean(h, 253)
        || h.contains(['@', '/', '?', '#', '\\', '%'])
        || h.chars().any(char::is_whitespace)
    {
        return None;
    }
    url::Host::parse(h).ok().map(|_| h.to_owned())
}
impl Book {
    pub(crate) fn browser_ready(&self) -> bool {
        self.application == application::Lifecycle::Ready
    }

    pub(crate) fn end_browser(&mut self, owner: &Owner) {
        if owner.area == Area::Browser {
            self.slots.retain(|item| item.owner != *owner);
        }
    }

    pub(crate) fn clear(&mut self) {
        self.slots.clear()
    }
    pub(crate) fn view(&mut self, o: Owner, base: &AppProxyConfig, mutable: bool) -> View {
        self.slots.retain(|s| s.expires > Instant::now());
        self.slots.retain(|s| s.owner != o || &s.base == base);
        let a = o.area;
        if !mutable {
            return View::of(a, base, None);
        }
        // Re-reading the same committed config is stable and does not invalidate
        // drafts in another component. A changed baseline never reuses its token.
        if let Some(s) = self.slots.iter().find(|s| s.owner == o && &s.base == base) {
            return View::of(a, base, Some(s.token.clone()));
        }
        if self.slots.len() >= MAX {
            self.slots.pop_front();
        }
        let id = token();
        self.slots.push_back(Slot {
            token: id.clone(),
            owner: o,
            base: base.clone(),
            expires: Instant::now() + TTL,
            choices: Default::default(),
            staged: vec![],
            saved: None,
        });
        View::of(a, base, Some(id))
    }
    fn slot(&mut self, o: &Owner, base: &AppProxyConfig, id: &str) -> Result<&mut Slot, String> {
        self.slots.retain(|s| s.expires > Instant::now());
        self.slots
            .iter_mut()
            .find(|s| s.token == id && &s.owner == o && &s.base == base)
            .ok_or_else(error)
    }
    pub(crate) fn options(
        &mut self,
        o: &Owner,
        base: &AppProxyConfig,
        id: &str,
        items: Vec<(String, String, String, u16)>,
    ) -> Result<Vec<OptionRow>, String> {
        let s = self.slot(o, base, id)?;
        if items.len() > 512 {
            return Err("proxy-session-limit".into());
        }
        s.choices
            .retain(|_, v| items.iter().any(|(k, _, _, _)| v == k));
        Ok(items
            .into_iter()
            .map(|(key, name, host, port)| {
                let handle = s
                    .choices
                    .iter()
                    .find(|(_, v)| **v == key)
                    .map(|(k, _)| k.clone())
                    .unwrap_or_else(|| {
                        let t = token();
                        s.choices.insert(t.clone(), key);
                        t
                    });
                OptionRow {
                    id: handle,
                    name: name.chars().filter(|c| !c.is_control()).take(160).collect(),
                    host: safe_host(&host).unwrap_or_default(),
                    port,
                }
            })
            .collect())
    }
    pub(crate) fn stage(
        &mut self,
        o: &Owner,
        base: &AppProxyConfig,
        id: &str,
        secret: String,
    ) -> Result<String, String> {
        if o.area != Area::Application {
            return Err(error());
        }
        self.stage_for(o, base, id, secret, None)
    }

    pub(crate) fn stage_browser(
        &mut self,
        o: &Owner,
        base: &AppProxyConfig,
        edit: &Edit,
        secret: String,
    ) -> Result<String, String> {
        if o.area != Area::Browser || edit.mode != "manual" || !edit.enabled {
            return Err(error());
        }
        let mut target = edit.clone();
        target.password_change = None;
        let planned = self.plan(o, base, &target)?;
        if planned.config.host.is_empty() {
            return Err("invalid-proxy-host".into());
        }
        self.stage_for(
            o,
            base,
            &edit.edit_id,
            secret,
            Some(recipient(&planned.config)),
        )
    }

    fn stage_for(
        &mut self,
        o: &Owner,
        base: &AppProxyConfig,
        id: &str,
        secret: String,
        recipient: Option<[u8; 32]>,
    ) -> Result<String, String> {
        let value = Zeroizing::new(secret);
        if value.is_empty() || value.len() > 8192 {
            return Err("invalid-proxy-password".into());
        }
        let s = self.slot(o, base, id)?;
        let t = token();
        if s.staged.len() >= 8 {
            return Err("proxy-staging-limit".into());
        }
        s.staged.push(Secret {
            recipient,
            kept: Default::default(),
            id: Uuid::new_v4(),
            token: t.clone(),
            value: Arc::new(value),
        });
        Ok(t)
    }
    pub(crate) fn discard(
        &mut self,
        o: &Owner,
        base: &AppProxyConfig,
        id: &str,
        t: &str,
    ) -> Result<(), String> {
        let s = self.slot(o, base, id)?;
        s.staged.retain(|v| v.token != t);
        Ok(())
    }
    pub(crate) fn plan(
        &mut self,
        o: &Owner,
        base: &AppProxyConfig,
        edit: &Edit,
    ) -> Result<Planned, String> {
        let s = self.slot(o, base, &edit.edit_id)?;
        if !matches!(edit.mode.as_str(), "manual" | "session")
            || !matches!(edit.kind.as_str(), "http" | "socks5")
            || edit.port == 0
        {
            return Err("invalid-proxy-mode".into());
        }
        let mut c = base.clone();
        c.enabled = edit.enabled;
        c.mode = edit.mode.clone();
        c.kind = edit.kind.clone();
        c.host = safe_host(&edit.host).ok_or("invalid-proxy-host")?;
        c.port = edit.port;
        let retarget = endpoint(base) != endpoint(&c);
        // A saved password must never silently accompany a new host, kind, port or
        // user. Explicit changes can clear it or stage a fresh replacement.
        if retarget {
            c.username.clear();
            c.password_ref.clear();
        }
        if let Some(u) = &edit.username_change {
            if !clean(u, 256) {
                return Err("invalid-proxy-username".into());
            }
            if u != &c.username {
                c.password_ref.clear()
            }
            c.username = u.clone();
        }
        let mut secret = None;
        if let Some(change) = &edit.password_change {
            if change.is_empty() {
                c.password_ref.clear()
            } else {
                let v = s
                    .staged
                    .iter()
                    .find(|v| v.token == *change)
                    .ok_or_else(error)?;
                if o.area == Area::Browser
                    && (c.mode != "manual" || v.recipient != Some(recipient(&c)))
                {
                    return Err(error());
                }
                c.password_ref = format!("vault:{}", v.id);
                secret = Some(v.clone());
            }
        }
        if let Some(change) = &edit.session_change {
            c.session_id = if change.is_empty() {
                String::new()
            } else {
                s.choices.get(change).cloned().ok_or_else(error)?
            }
        }
        Ok(Planned { config: c, secret })
    }
    pub(crate) fn share_session(
        &mut self,
        o: &Owner,
        base: &AppProxyConfig,
        id: &str,
        c: &AppProxyConfig,
        create: impl FnOnce(&str) -> Result<(), String>,
    ) -> Result<String, String> {
        let s = self.slot(o, base, id)?;
        let sid = if let Some((old, row)) = &s.saved
            && old == c
        {
            row.clone()
        } else {
            if s.choices.len() >= 512 {
                return Err("proxy-session-limit".into());
            }
            let row = Uuid::new_v4().to_string();
            create(&row)?;
            s.saved = Some((c.clone(), row.clone()));
            row
        };
        if let Some((key, _)) = s.choices.iter().find(|(_, v)| **v == sid) {
            return Ok(key.clone());
        }
        let t = token();
        s.choices.insert(t.clone(), sid);
        Ok(t)
    }
}
#[cfg(test)]
mod tests;
