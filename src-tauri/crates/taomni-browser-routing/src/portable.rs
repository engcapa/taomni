//! Versioned, filesystem-independent browser backup payload. No persistent
//! keys, login stores, local file handles, grants, server credentials, tasks
//! or live navigation/checkpoint types can be serialized through this schema.
use crate::{RouteRule, RouteSelector, normalize, startup::StartupMode};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use url::Url;
pub const MAX_BYTES: usize = 32 * 1024 * 1024;
pub const MAX_ENTRIES: usize = 100_000;
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum LinkTarget {
    Internal,
    System,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum HtmlNetwork {
    Block,
    Ask,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ProxyKind {
    Http,
    Socks5,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "mode", rename_all = "camelCase", deny_unknown_fields)]
pub enum Network {
    Direct,
    Application,
    Manual {
        kind: ProxyKind,
        host: String,
        port: u16,
    },
    Reconfigure,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Preferences {
    pub link: LinkTarget,
    pub search: String,
    pub network: Network,
    pub html_scripts: bool,
    pub html_network: HtmlNetwork,
    pub html_route: Network,
    pub show_completed: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Visit {
    pub url: String,
    pub title: String,
    pub visited_at: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Identity {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    pub preferences: Preferences,
    pub bookmarks: Vec<Bookmark>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<Vec<Visit>>,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Profile {
    pub version: u32,
    pub default_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_id: Option<String>,
    pub startup: StartupMode,
    pub identities: Vec<Identity>,
    pub rules: Vec<RouteRule>,
    /// A rule referencing a deliberately removed identity must remain unresolved;
    /// an import must not fall through to a different active identity.
    pub unavailable_targets: Vec<String>,
    pub history_included: bool,
}
fn text(s: &str, max: usize) -> bool {
    s.len() <= max && !s.chars().any(char::is_control)
}
fn uid(s: &str) -> bool {
    (4..=96).contains(&s.len())
        && s.bytes()
            .all(|v| v.is_ascii_alphanumeric() || v == b'-' || v == b'_')
}
fn web(s: &str) -> bool {
    text(s, 32768)
        && Url::parse(s).is_ok_and(|u| {
            matches!(u.scheme(), "http" | "https")
                && u.has_host()
                && u.username().is_empty()
                && u.password().is_none()
        })
}
fn network(n: &Network) -> bool {
    if let Network::Manual { host, port, .. } = n {
        *port > 0
            && text(host, 253)
            && !host.starts_with('-')
            && url::Host::parse(host).is_ok()
            && !host
                .bytes()
                .any(|v| matches!(v, b'/' | b'@' | b'?' | b'#' | b'\\'))
    } else {
        true
    }
}
pub fn safe_icon(s: &str) -> bool {
    matches!(s, "person" | "work" | "home")
}
pub fn safe_color(s: &str) -> bool {
    matches!(s, "blue" | "green" | "purple" | "orange")
}
impl Profile {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.version != 1 {
            return Err("browser-backup-version");
        }
        if self.identities.is_empty()
            || self.identities.len() > 1024
            || self.rules.len() > 512
            || self.unavailable_targets.len() > 512
        {
            return Err("browser-backup-size");
        }
        let mut ids = HashSet::new();
        let mut count = 0usize;
        for i in &self.identities {
            if !uid(&i.id)
                || !ids.insert(i.id.as_str())
                || i.name.trim().is_empty()
                || i.name.chars().count() > 64
                || !text(&i.name, 256)
            {
                return Err("browser-backup-identity");
            }
            if i.icon.as_deref().is_some_and(|v| !safe_icon(v))
                || i.color.as_deref().is_some_and(|v| !safe_color(v))
            {
                return Err("browser-backup-appearance");
            }
            let p = &i.preferences;
            if p.search.matches("{query}").count() != 1
                || !web(&p.search.replace("{query}", "q"))
                || !network(&p.network)
                || !network(&p.html_route)
            {
                return Err("browser-backup-preferences");
            }
            if i.history.is_some() != self.history_included {
                return Err("browser-backup-history-scope");
            }
            count = count
                .saturating_add(i.bookmarks.len())
                .saturating_add(i.history.as_ref().map_or(0, Vec::len));
            if count > MAX_ENTRIES {
                return Err("browser-backup-size");
            }
            for m in &i.bookmarks {
                if !web(&m.url) || !text(&m.title, 4096) {
                    return Err("browser-backup-bookmark");
                }
            }
            if let Some(history) = &i.history {
                for v in history {
                    if v.visited_at == 0 || !web(&v.url) || !text(&v.title, 4096) {
                        return Err("browser-backup-visit");
                    }
                }
            }
        }
        let active = |id: &str| self.identities.iter().any(|i| i.enabled && i.id == id);
        if !active(&self.default_id) || self.last_id.as_deref().is_some_and(|id| !active(id)) {
            return Err("browser-backup-default");
        }
        let mut unavailable = HashSet::new();
        for id in &self.unavailable_targets {
            if !uid(id) || ids.contains(id.as_str()) || !unavailable.insert(id.as_str()) {
                return Err("browser-backup-target");
            }
        }
        let mut keys = HashSet::new();
        let mut selectors = HashSet::new();
        for r in &self.rules {
            if !uid(&r.id)
                || !keys.insert(&r.id)
                || (!ids.contains(r.identity_id.as_str())
                    && !unavailable.contains(r.identity_id.as_str()))
            {
                return Err("browser-backup-rule");
            }
            if normalize(&r.selector).ok().as_ref() != Some(&r.selector) {
                return Err("browser-backup-selector");
            }
            let key = match &r.selector {
                RouteSelector::ExactHost { authority } => ("host", authority),
                RouteSelector::Subdomain { suffix } => ("suffix", suffix),
                RouteSelector::Module { module_id } => ("module", module_id),
            };
            if !selectors.insert(key) {
                return Err("browser-backup-selector");
            }
        }
        Ok(())
    }
}

struct Limited(Vec<u8>);
impl std::io::Write for Limited {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > MAX_BYTES.saturating_sub(self.0.len()) {
            return Err(std::io::Error::other("portable browser size limit"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
pub fn encode(profile: &Profile) -> Result<Vec<u8>, &'static str> {
    profile.validate()?;
    let mut bounded = Limited(Vec::new());
    serde_json::to_writer(&mut bounded, profile).map_err(|_| "browser-backup-size")?;
    Ok(bounded.0)
}
pub fn decode(bytes: &[u8]) -> Result<Profile, &'static str> {
    if bytes.len() > MAX_BYTES {
        return Err("browser-backup-size");
    }
    let profile: Profile = serde_json::from_slice(bytes).map_err(|_| "browser-backup-format")?;
    profile.validate()?;
    Ok(profile)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Profile {
        Profile {
            version: 1,
            default_id: "idn-one".into(),
            last_id: None,
            startup: StartupMode::Ask,
            history_included: false,
            unavailable_targets: vec!["idn-retired".into()],
            rules: vec![RouteRule {
                id: "rule-one".into(),
                identity_id: "idn-retired".into(),
                selector: RouteSelector::ExactHost {
                    authority: "example.org".into(),
                },
            }],
            identities: vec![Identity {
                id: "idn-one".into(),
                name: "Ordinary".into(),
                enabled: true,
                icon: Some("work".into()),
                color: None,
                preferences: Preferences {
                    link: LinkTarget::Internal,
                    search: "https://search.example/?q={query}".into(),
                    network: Network::Reconfigure,
                    html_scripts: false,
                    html_network: HtmlNetwork::Block,
                    html_route: Network::Direct,
                    show_completed: true,
                },
                bookmarks: vec![Bookmark {
                    url: "https://example.org/book".into(),
                    title: "Book".into(),
                }],
                history: None,
            }],
        }
    }
    #[test]
    fn typed_roundtrip_and_default_excludes_sensitive_categories() {
        let f = fixture();
        let bytes = encode(&f).unwrap();
        assert_eq!(decode(&bytes).unwrap(), f);
        let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let record = &v["identities"][0];
        assert!(record.get("history").is_none());
        for field in [
            "cookieStore",
            "grants",
            "downloads",
            "key",
            "vault",
            "filePath",
            "checkpoint",
        ] {
            assert!(record.get(field).is_none())
        }
        assert_eq!(record["preferences"]["network"]["mode"], "reconfigure");
        assert_eq!(v["unavailableTargets"][0], "idn-retired");
    }
    #[test]
    fn scope_and_reference_validation_is_all_or_nothing() {
        let mut f = fixture();
        f.identities[0].history = Some(vec![]);
        assert!(encode(&f).is_err());
        f.history_included = true;
        assert!(encode(&f).is_ok());
        f.rules[0].identity_id = "idn-missing".into();
        assert!(encode(&f).is_err());
        f.rules.clear();
        f.identities[0].enabled = false;
        assert!(encode(&f).is_err());
    }
    #[test]
    fn importer_rejects_nonportable_variants_and_incompatible_versions() {
        let raw = encode(&fixture()).unwrap();
        let mut v: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        v["identities"][0]["localGrant"] = true.into();
        assert_eq!(
            decode(&serde_json::to_vec(&v).unwrap()).unwrap_err(),
            "browser-backup-format"
        );
        let mut f = fixture();
        f.identities[0].icon = Some("custom-local-icon".into());
        assert!(encode(&f).is_err());
        f.identities[0].icon = None;
        f.version = 2;
        assert_eq!(encode(&f).unwrap_err(), "browser-backup-version");
    }
    #[test]
    fn history_is_explicit_and_user_urls_never_become_paths() {
        let mut f = fixture();
        f.history_included = true;
        f.identities[0].history = Some(vec![Visit {
            url: "https://example.org/visited".into(),
            title: "Visited".into(),
            visited_at: 7,
        }]);
        assert_eq!(decode(&encode(&f).unwrap()).unwrap(), f);
        f.identities[0].bookmarks[0].url = "local document".into();
        assert!(encode(&f).is_err());
    }
}
