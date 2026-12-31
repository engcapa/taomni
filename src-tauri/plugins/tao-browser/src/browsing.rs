//! Browsing records are produced only by committed top-level native events.
//! Checkpoints carry ordinary GET destinations, never cookies, page storage,
//! form bodies, credentials, helper handles or operation tokens.
use crate::profile::web;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use taomni_browser_routing::{
    portable::{self, Network, Profile, Visit},
    portable_mapping,
    startup::StartupMode,
};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Transition {
    New,
    BackForward,
    Reload,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Context {
    Ordinary,
    Private,
}
pub struct Commit<'a> {
    pub context: Context,
    pub transition: Transition,
    pub tab: Uuid,
    pub url: &'a str,
    pub title: &'a str,
    pub timestamp: u64,
    pub main_frame: bool,
    pub successful: bool,
    pub replayable_get: bool,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Records {
    history: Vec<Visit>,
    tabs: BTreeMap<String, String>,
}
impl Records {
    pub fn commit(&mut self, event: Commit<'_>) -> Result<(), &'static str> {
        if event.context == Context::Private || !event.main_frame || !event.successful {
            return Ok(());
        }
        let key = event.tab.to_string();
        self.tabs.remove(&key);
        if !event.replayable_get {
            return Ok(());
        }
        let url = web(event.url)?.to_string();
        if event.timestamp == 0 {
            return Err("invalid-time");
        }
        if self.tabs.len() < 128 {
            self.tabs.insert(key, url.clone());
        }
        if event.transition == Transition::New {
            let title = event
                .title
                .chars()
                .filter(|c| !c.is_control())
                .take(256)
                .collect();
            self.history.push(Visit {
                url,
                title,
                visited_at: event.timestamp,
            });
            if self.history.len() > 5000 {
                self.history.remove(0);
            }
        }
        Ok(())
    }
    pub fn close(&mut self, tab: Uuid) {
        self.tabs.remove(&tab.to_string());
    }
    pub fn clear(&mut self) {
        self.history.clear();
        self.tabs.clear();
    }
    pub fn visits(&self) -> &[Visit] {
        &self.history
    }
    pub fn restore(
        &self,
        identity_enabled: bool,
        gate: impl Fn(&url::Url) -> bool,
    ) -> Result<Vec<url::Url>, &'static str> {
        if !identity_enabled || self.tabs.len() > 128 {
            return Err("restore-blocked");
        }
        self.tabs
            .values()
            .map(|raw| {
                let url = web(raw)?;
                if !gate(&url) {
                    return Err("restore-blocked");
                }
                Ok(url)
            })
            .collect()
    }
}

pub fn export(
    profile: &Profile,
    history: Option<&BTreeMap<String, Records>>,
) -> Result<Vec<u8>, &'static str> {
    let mut snapshot = profile.clone();
    snapshot.history_included = history.is_some();
    for i in &mut snapshot.identities {
        i.history = history.map(|all| {
            all.get(&i.id)
                .map(|r| r.history.clone())
                .unwrap_or_default()
        });
    }
    portable::encode(&snapshot)
}

/// Staging is entirely in memory. Install only under an exclusive restore
/// lease after the complete candidate has been approved.
pub fn stage_restore(
    bytes: &[u8],
    accept_history: bool,
) -> Result<(Profile, BTreeMap<String, Records>), &'static str> {
    let mut profile = portable::decode(bytes)?;
    let ids = portable_mapping::sources(&profile)
        .into_iter()
        .map(|id| (id.to_owned(), format!("idn-{}", Uuid::new_v4().simple())))
        .collect::<BTreeMap<_, _>>();
    portable_mapping::validate(&profile, &ids)?;
    let mut records = BTreeMap::new();
    profile.default_id = ids[&profile.default_id].clone();
    profile.last_id = None;
    profile.startup = StartupMode::Ask;
    profile.history_included = false;
    for id in &mut profile.unavailable_targets {
        *id = ids[id].clone();
    }
    for rule in &mut profile.rules {
        rule.id = Uuid::new_v4().to_string();
        rule.identity_id = ids[&rule.identity_id].clone();
    }
    for i in &mut profile.identities {
        i.id = ids[&i.id].clone();
        if !matches!(i.preferences.network, Network::Direct) {
            i.preferences.network = Network::Reconfigure;
        }
        i.preferences.html_scripts = false;
        i.preferences.html_network = portable::HtmlNetwork::Block;
        i.preferences.html_route = Network::Direct;
        for bookmark in &i.bookmarks {
            web(&bookmark.url)?;
        }
        if let Some(history) = i.history.take()
            && accept_history
        {
            for visit in &history {
                web(&visit.url)?;
            }
            if history.len() > 5000 {
                return Err("history-limit");
            }
            records.insert(
                i.id.clone(),
                Records {
                    history,
                    tabs: BTreeMap::new(),
                },
            );
        }
    }
    profile.validate()?;
    Ok((profile, records))
}
