//! Opt-in continuation for ordinary tabs. This is a local suggestion, never
//! a navigation grant. The source of the URL must be both a foreground request
//! and a verified, successful, cacheable main-frame GET in the signed client.
use crate::{
    profile::{Settings, web},
    runtime::Owner,
    store::Store,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
use taomni_browser_routing::{public_web, startup::StartupMode};
use taomni_plugin_api::{ErrorCode, RpcError};
use uuid::Uuid;

const FILE: &str = "resume-v1.json";
const LIMIT: usize = 2048;
const MAX_SITES: usize = 128;

fn eligible(raw: &str) -> bool {
    raw.len() <= LIMIT
        && web(raw).is_ok_and(|url| {
            url.scheme() == "https"
                && url.as_str() == raw
                && url.query().is_none()
                && url.fragment().is_none()
                // Local and private pages are available for interactive
                // navigation, never an automatic restart destination.
                && public_web::accepts(&url)
        })
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Journal {
    schema: u8,
    generation: Uuid,
    sites: BTreeMap<String, String>,
}

struct State {
    store: Store,
    journal: Journal,
    previous: BTreeMap<String, Uuid>,
    live: BTreeMap<String, Uuid>,
    enabled: bool,
    failed: bool,
}

fn stale() -> RpcError {
    RpcError::new(ErrorCode::InvalidState, "browser-stale")
}

impl State {
    fn update(&mut self, change: impl FnOnce(&mut Journal)) -> Result<(), RpcError> {
        let mut next = self.journal.clone();
        change(&mut next);
        if next.sites.len() > MAX_SITES {
            return Err(stale());
        }
        if let Err(error) = self.store.write(FILE, &next, || Ok(())) {
            self.failed = true;
            return Err(error);
        }
        self.journal = next;
        self.failed = false;
        Ok(())
    }

    fn remove(&mut self, id: &str) -> Result<(), RpcError> {
        if self.journal.sites.contains_key(id) {
            self.update(|next| {
                next.sites.remove(id);
            })?;
        }
        self.live.remove(id);
        self.previous.remove(id);
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct Recovery(Arc<Mutex<State>>);
impl Recovery {
    pub fn open(store: &Store, settings: &Settings, generation: Uuid) -> Self {
        let enabled = settings.profile.startup == StartupMode::AutoRestore;
        let mut journal = Journal {
            schema: 1,
            generation,
            sites: BTreeMap::new(),
        };
        let mut failed = false;
        if enabled {
            match store.read(FILE) {
                Ok(None) => (),
                Ok(Some(data)) => match serde_json::from_slice::<Journal>(&data) {
                    Ok(data)
                        if data.schema == 1
                            && data.sites.len() <= MAX_SITES
                            && data.sites.values().all(|raw| eligible(raw)) =>
                    {
                        if data.generation == generation {
                            journal.sites = data.sites;
                            journal.sites.retain(|key, _| {
                                settings
                                    .profile
                                    .identities
                                    .iter()
                                    .any(|i| i.enabled && &i.id == key)
                            });
                        }
                    }
                    _ => failed = true,
                },
                Err(_) => failed = true,
            }
        }
        let previous = journal
            .sites
            .keys()
            .map(|id| (id.clone(), Uuid::new_v4()))
            .collect();
        Self(Arc::new(Mutex::new(State {
            store: store.clone(),
            journal,
            previous,
            live: BTreeMap::new(),
            enabled,
            failed,
        })))
    }

    pub fn status(&self, id: &str) -> Value {
        let Ok(inner) = self.0.lock() else {
            return json!({"failed":true});
        };
        if !inner.enabled {
            return Value::Null;
        }
        if inner.failed {
            return json!({"failed":true});
        }
        match (inner.previous.get(id), inner.journal.sites.get(id)) {
            (Some(key), Some(address)) => json!({"id": key, "address": address}),
            _ => Value::Null,
        }
    }

    pub fn discard(&self, id: &str, expected: Uuid) -> Result<(), RpcError> {
        let mut inner = self.0.lock().map_err(|_| stale())?;
        if inner.previous.get(id) != Some(&expected) {
            return Err(stale());
        }
        inner.remove(id)
    }

    // Hold the decision lock over both writes. A failure to change the
    // startup mode can erase an old suggestion but cannot revive or create one.
    pub fn set_mode(
        &self,
        mode: StartupMode,
        save: impl FnOnce() -> Result<(), RpcError>,
    ) -> Result<(), RpcError> {
        let mut inner = self.0.lock().map_err(|_| stale())?;
        let enabled = mode == StartupMode::AutoRestore;
        if enabled != inner.enabled {
            inner.update(|next| next.sites.clear())?;
            inner.live.clear();
            inner.previous.clear();
        }
        save()?;
        inner.enabled = enabled;
        Ok(())
    }

    pub fn forget(&self, id: &str) -> Result<(), RpcError> {
        self.0.lock().map_err(|_| stale())?.remove(id)
    }

    pub fn attach(&self, owner: &Owner, destination: &url::Url) -> Binding {
        Binding {
            registry: self.clone(),
            identity: owner.identity.to_string(),
            surface: owner.surface,
            requested: Some(destination.to_string()),
            sequence: 1,
            closing: false,
        }
    }
}

pub(crate) struct Binding {
    registry: Recovery,
    identity: String,
    surface: Uuid,
    requested: Option<String>,
    sequence: u32,
    closing: bool,
}

impl Binding {
    // Called only after the session validator accepted this command.
    pub fn command(&mut self, bytes: &[u8]) {
        if let Ok(command) = serde_json::from_slice::<Value>(bytes) {
            if command["kind"] == "navigate" {
                self.sequence = self.sequence.saturating_add(1);
                self.requested = command["address"].as_str().map(String::from);
            } else if command["kind"] == "close" {
                self.closing = command["force"] == false;
            }
        }
    }

    // A zero sequence invalidates this surface on a new top-level commit.
    // CEF history, page scripts and redirects cannot create a suggestion
    // merely by committing a different, otherwise replayable URL.
    fn invalidated(&self) {
        let Ok(mut inner) = self.registry.0.lock() else {
            return;
        };
        if inner.live.get(&self.identity) == Some(&self.surface) {
            let _ = inner.remove(&self.identity);
        }
    }

    pub fn committed(&mut self, sequence: u32) {
        if sequence == 0 {
            return self.invalidated();
        }
        if sequence != self.sequence {
            return;
        }
        let Some(raw) = self.requested.take().filter(|url| eligible(url)) else {
            return;
        };
        let Ok(mut inner) = self.registry.0.lock() else {
            return;
        };
        if !inner.enabled {
            return;
        }
        if inner
            .update(|next| {
                next.sites.insert(self.identity.clone(), raw);
            })
            .is_ok()
        {
            inner.live.insert(self.identity.clone(), self.surface);
            inner.previous.remove(&self.identity);
        }
    }

    pub fn closed(&mut self) {
        if self.closing {
            self.invalidated();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, Store, Settings, Owner) {
        let root = tempfile::tempdir().unwrap();
        let (store, settings) = Store::open(&root.path().canonicalize().unwrap()).unwrap();
        let owner = Owner {
            generation: Uuid::new_v4(),
            identity: settings.profile.default_id.parse().unwrap(),
            host: Uuid::new_v4(),
            surface: Uuid::new_v4(),
            window: Uuid::new_v4(),
            route_revision: 0,
        };
        (root, store, settings, owner)
    }

    #[test]
    fn opt_in_direct_foreground_get_only_across_restarts() {
        let (_root, store, mut settings, owner) = setup();
        let id = &settings.profile.default_id;
        let url = web("https://example.org/initial").unwrap();
        let book = Recovery::open(&store, &settings, owner.generation);
        book.attach(&owner, &url).committed(1);
        assert!(store.read(FILE).unwrap().is_none());
        settings.profile.startup = StartupMode::AutoRestore;
        book.set_mode(settings.profile.startup, || Ok(())).unwrap();
        let mut page = book.attach(&owner, &url);
        let reload = || Recovery::open(&store, &settings, owner.generation);
        assert!(reload().status(id).is_null());
        page.command(br#"{"kind":"navigate","address":"https://example.org/last"}"#);
        page.committed(1);
        assert!(reload().status(id).is_null());
        page.committed(2);
        assert!(book.status(id).is_null());
        assert_eq!(reload().status(id)["address"], "https://example.org/last");
        let other = Uuid::new_v4();
        assert!(
            Recovery::open(&store, &settings, other)
                .status(id)
                .is_null()
        );
        page.command(br#"{"kind":"close","force":true}"#);
        page.closed();
        let previous = reload();
        let key = previous.status(id)["id"].as_str().unwrap().parse().unwrap();
        assert!(previous.discard(id, Uuid::new_v4()).is_err());
        previous.discard(id, key).unwrap();
        assert!(reload().status(id).is_null());
        assert!(previous.discard(id, key).is_err());
    }

    #[test]
    fn rejected_candidates_and_old_tab_close_cannot_replace_the_last_open_tab() {
        let (_root, store, mut settings, mut owner) = setup();
        settings.profile.startup = StartupMode::AutoRestore;
        let id = &settings.profile.default_id;
        let book = Recovery::open(&store, &settings, owner.generation);
        let reload = || Recovery::open(&store, &settings, owner.generation);
        for raw in [
            "http://example.org/",
            "https://127.0.0.1/",
            "https://[::1]/",
            "https://localhost:7443/",
            "https://192.168.1.5/",
            "https://build-box/",
            "https://example.org/?key=value",
            "https://example.org/#private",
            "https://login@example.org/",
        ] {
            book.attach(&owner, &url::Url::parse(raw).unwrap())
                .committed(1);
            assert!(store.read(FILE).unwrap().is_none());
        }
        let mut first = book.attach(&owner, &web("https://example.org/first").unwrap());
        first.committed(1);
        owner.surface = Uuid::new_v4();
        let mut second = book.attach(&owner, &web("https://example.org/second").unwrap());
        second.committed(1);
        first.command(br#"{"kind":"close","force":false}"#);
        first.closed();
        assert_eq!(reload().status(id)["address"], "https://example.org/second");
        second.committed(0);
        second.committed(1);
        assert!(reload().status(id).is_null());
        second.command(br#"{"kind":"navigate","address":"https://example.org/third"}"#);
        second.committed(2);
        second.command(br#"{"kind":"close","force":false}"#);
        assert_eq!(reload().status(id)["address"], "https://example.org/third");
        second.closed();
        assert!(reload().status(id).is_null());
    }
}
