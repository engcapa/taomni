use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use taomni_browser_routing::{
    RouteRule, RouteSelector, address_space, browser_web, normalize,
    portable::{
        Bookmark, HtmlNetwork, Identity, LinkTarget, Network, Preferences, Profile, ProxyKind,
    },
    proxy_endpoint::Endpoint,
    select,
    startup::StartupMode,
};
use url::Url;
use uuid::Uuid;

type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Settings {
    pub profile: Profile,
    // Retain an independent proxy when switching to direct/application.
    custom: BTreeMap<String, Network>,
    // Runtime overlay from the local SDK writer lease. Keep the strict V2
    // wire format on disk even when an independent proxy is configured.
    #[serde(skip)]
    pub(crate) bindings: BTreeMap<String, Uuid>,
}

#[derive(Deserialize)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(crate) enum Edit {
    DiscardRecovery {
        id: Uuid,
    },
    ForgetDenial {
        id: Uuid,
    },
    StopDiagnostic {
        id: uuid::Uuid,
    },
    RetryCleanup,
    SetSandboxPrompt {
        value: crate::local_policy::SandboxPrompt,
        policy_revision: u64,
    },
    Create {
        name: String,
    },
    Rename {
        name: String,
    },
    Appearance {
        icon: String,
        color: String,
    },
    SetDefault,
    Enable {
        enabled: bool,
    },
    Remove,
    Startup {
        mode: StartupMode,
    },
    Search {
        template: String,
    },
    Network {
        mode: Mode,
    },
    ResetNetwork,
    BindProxy {
        binding: Uuid,
    },
    SaveProxy {
        kind: ProxyKind,
        host: String,
        port: u16,
    },
    AddRule {
        selector: RouteSelector,
    },
    DeleteRule {
        rule_id: String,
    },
    Bookmark {
        title: String,
        url: String,
    },
    Unbookmark {
        url: String,
    },
    ClearBookmarks,
    ShowCompleted {
        enabled: bool,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Mode {
    None,
    App,
    Custom,
}

fn identity(name: String) -> Identity {
    Identity {
        id: Uuid::new_v4().to_string(),
        name,
        enabled: true,
        color: None,
        icon: None,
        history: None,
        bookmarks: Vec::new(),
        preferences: Preferences {
            link: LinkTarget::Internal,
            search: "https://www.bing.com/search?q={query}".into(),
            network: Network::Direct,
            html_scripts: false,
            html_network: HtmlNetwork::Block,
            html_route: Network::Direct,
            show_completed: true,
        },
    }
}

fn manual(kind: ProxyKind, host: &str, port: u16) -> Result<Network> {
    let scheme = match kind {
        ProxyKind::Http => "http",
        ProxyKind::Socks5 => "socks5",
    };
    let endpoint = Endpoint::parse(scheme, host, port)?;
    let host = if endpoint.host.contains(':') {
        format!("[{}]", endpoint.host)
    } else {
        endpoint.host
    };
    Ok(Network::Manual { kind, host, port })
}

pub(crate) fn web(raw: &str) -> Result<Url> {
    checked_url(raw, false)
}

// The signed lab may own two exact loopback TLS destinations. They must
// use its origin-pinned path even though ordinary localhost is now allowed.
pub(crate) fn page_web(raw: &str) -> Result<Url> {
    checked_url(raw, true)
}

pub(crate) fn ordinary_page(url: &Url) -> bool {
    browser_web::accepts(url) && !controlled_tls(url)
}

fn checked_url(raw: &str, page: bool) -> Result<Url> {
    if raw.len() > 8192 || raw.chars().any(|c| c.is_control() || c == '\\') {
        return Err("invalid-url");
    }
    let url = Url::parse(raw).map_err(|_| "invalid-url")?;
    if !matches!(url.scheme(), "https" | "http")
        || !url.has_host()
        || !url.username().is_empty()
        || url.password().is_some()
        || !(ordinary_page(&url)
            || page && controlled_tls(&url)
            || page
                && url.scheme() == "http"
                && url.host_str() == Some("document.taomni.test")
                && url.port().is_some_and(|p| p >= 1024))
        || taomni_egress_forwarder::is_reserved_address(&url)
    {
        return Err("invalid-url");
    }
    Ok(url)
}

fn controlled_tls(_url: &Url) -> bool {
    #[cfg(all(
        windows,
        any(target_arch = "x86_64", target_arch = "aarch64"),
        feature = "windows-cef-candidate"
    ))]
    {
        crate::windows::tls_document(_url)
    }
    #[cfg(not(all(
        windows,
        any(target_arch = "x86_64", target_arch = "aarch64"),
        feature = "windows-cef-candidate"
    )))]
    {
        false
    }
}

// Classify the authority before treating text as search terms. Never send
// localhost:port, a single-label intranet URL or a typed IP to a search engine.
fn address_input(raw: &str, parse: fn(&str) -> Result<Url>) -> Result<Option<Url>> {
    if raw.contains("://") {
        return parse(raw).map(Some);
    }
    let authority = raw.split(['/', '?', '#']).next().unwrap_or_default();
    let has_port = !authority.ends_with(']') && authority.contains(':');
    if has_port {
        let (name, digits) = authority.rsplit_once(':').ok_or("invalid-url")?;
        if name.is_empty()
            || digits.is_empty()
            || !digits.bytes().all(|c| c.is_ascii_digit())
            || matches!(
                name.to_ascii_lowercase().as_str(),
                "file"
                    | "data"
                    | "javascript"
                    | "blob"
                    | "tauri"
                    | "mailto"
                    | "about"
                    | "http"
                    | "https"
                    | "ftp"
            )
        {
            return Err("invalid-url");
        }
    }
    if raw.contains(char::is_whitespace) {
        return if has_port {
            Err("invalid-url")
        } else {
            Ok(None)
        };
    }
    if !(has_port
        || authority.contains('.')
        || authority.starts_with('[')
        || authority.eq_ignore_ascii_case("localhost")
        || !authority.is_empty() && raw.contains('/')
        || authority.is_ascii() && authority.contains('-'))
    {
        return Ok(None);
    }
    let url = parse(&format!("https://{raw}"))?;
    let local = address_space::protected(&url)
        || url.host_str().is_some_and(|name| {
            let name = name.trim_end_matches('.');
            name.ends_with(".lan") || name.ends_with(".internal") || name.ends_with(".corp")
        });
    if url.port() == Some(80) || local && !authority.ends_with(":443") {
        return parse(&format!("http://{raw}")).map(Some);
    }
    Ok(Some(url))
}

fn search(template: &str, terms: &str) -> Result<Url> {
    let encoded: String = url::form_urlencoded::byte_serialize(terms.as_bytes()).collect();
    let fixed = web(&template.replace("{query}", "probe"))?;
    let target = web(&template.replace("{query}", &encoded))?;
    if fixed.scheme() != "https"
        || fixed.origin() != target.origin()
        || template.matches("{query}").count() != 1
        || !template
            .split_once("://")
            .and_then(|(_, tail)| tail.split_once('/'))
            .is_some_and(|(_, path)| path.contains("{query}"))
    {
        return Err("invalid-search");
    }
    Ok(target)
}

impl Default for Settings {
    fn default() -> Self {
        let first = identity("Default".into());
        Self {
            profile: Profile {
                version: 1,
                default_id: first.id.clone(),
                last_id: None,
                startup: StartupMode::Ask,
                identities: vec![first],
                rules: vec![],
                unavailable_targets: vec![],
                history_included: false,
            },
            custom: BTreeMap::new(),
            bindings: BTreeMap::new(),
        }
    }
}

impl Settings {
    pub(super) fn can_bind(&self, id: &str) -> bool {
        !self.custom.contains_key(id) && self.profile.identities.iter().any(|i| i.id == id)
    }

    pub fn validate(&self) -> Result<()> {
        let p = &self.profile;
        p.validate()?;
        if p.history_included || p.identities.len() > 128 {
            return Err("invalid-profile");
        }
        if self.bindings.iter().any(|(id, key)| {
            key.get_version_num() != 4
                || self.custom.contains_key(id)
                || !p.identities.iter().any(|i| i.id == *id)
        }) || self
            .bindings
            .values()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            != self.bindings.len()
        {
            return Err("invalid-proxy-binding");
        }
        for (id, value) in &self.custom {
            let Network::Manual { kind, host, port } = value else {
                return Err("invalid-proxy");
            };
            if !p.identities.iter().any(|i| i.id == *id) || manual(*kind, host, *port)? != *value {
                return Err("invalid-proxy");
            }
        }
        for i in &p.identities {
            search(&i.preferences.search, "a b")?;
            if matches!(i.preferences.network, Network::Manual { .. })
                && self.custom.get(&i.id) != Some(&i.preferences.network)
            {
                return Err("invalid-proxy");
            }
            for b in &i.bookmarks {
                web(&b.url)?;
            }
        }
        Ok(())
    }

    pub fn edit(&mut self, id: &str, edit: Edit) -> Result<()> {
        let p = &mut self.profile;
        let i = p
            .identities
            .iter_mut()
            .find(|i| i.id == id)
            .ok_or("unknown-identity")?;
        match edit {
            Edit::DiscardRecovery { .. }
            | Edit::ForgetDenial { .. }
            | Edit::StopDiagnostic { .. }
            | Edit::RetryCleanup
            | Edit::SetSandboxPrompt { .. } => {
                return Err("local-only");
            }
            Edit::Create { name } => p.identities.push(identity(name.trim().to_owned())),
            Edit::Rename { name } => i.name = name.trim().to_owned(),
            Edit::Appearance { icon, color } => {
                i.icon = Some(icon);
                i.color = Some(color);
            }
            Edit::SetDefault => p.default_id = id.into(),
            Edit::Enable { enabled } => i.enabled = enabled,
            Edit::Remove => {
                if id == p.default_id {
                    return Err("default-identity");
                }
                if p.rules.iter().any(|r| r.identity_id == id) {
                    p.unavailable_targets.push(id.into());
                }
                p.identities.retain(|item| item.id != id);
                self.custom.remove(id);
                self.bindings.remove(id);
                if p.last_id.as_deref() == Some(id) {
                    p.last_id = None;
                }
            }
            Edit::Startup { mode } => p.startup = mode,
            Edit::Search { template } => i.preferences.search = template.trim().to_owned(),
            Edit::Network { mode } => {
                i.preferences.network = match mode {
                    Mode::None => Network::Direct,
                    Mode::App => Network::Application,
                    Mode::Custom => self.custom.get(id).cloned().unwrap_or(Network::Reconfigure),
                }
            }
            Edit::ResetNetwork => {
                self.custom.remove(id);
                self.bindings.remove(id);
                i.preferences.network = Network::Direct;
            }
            Edit::BindProxy { binding } => {
                self.custom.remove(id);
                self.bindings.insert(id.to_owned(), binding);
                // No endpoint from a prior machine or missing local key can
                // become a direct route on restore or a version rollback.
                i.preferences.network = Network::Reconfigure;
            }
            Edit::SaveProxy { kind, host, port } => {
                self.bindings.remove(id);
                let route = manual(kind, &host, port)?;
                self.custom.insert(id.into(), route.clone());
                i.preferences.network = route;
            }
            Edit::AddRule { selector } => {
                let selector = normalize(&selector).map_err(|_| "invalid-selector")?;
                p.rules.push(RouteRule {
                    id: Uuid::new_v4().to_string(),
                    selector,
                    identity_id: id.into(),
                });
            }
            Edit::DeleteRule { rule_id } => {
                let old = p.rules.len();
                p.rules.retain(|r| r.id != rule_id);
                if old == p.rules.len() {
                    return Err("unknown-rule");
                }
                p.unavailable_targets
                    .retain(|target| p.rules.iter().any(|r| &r.identity_id == target));
            }
            Edit::Bookmark { title, url } => {
                let url = web(&url)?.to_string();
                i.bookmarks.retain(|b| b.url != url);
                i.bookmarks.insert(
                    0,
                    Bookmark {
                        title: title.trim().to_owned(),
                        url,
                    },
                );
            }
            Edit::Unbookmark { url } => i.bookmarks.retain(|b| b.url != url),
            Edit::ClearBookmarks => i.bookmarks.clear(),
            Edit::ShowCompleted { enabled } => i.preferences.show_completed = enabled,
        }
        self.validate()
    }

    /// Preview only. A navigation permit can never be derived from this result.
    pub fn resolve(
        &self,
        input: &str,
        explicit: Option<&str>,
        module: Option<&str>,
    ) -> Result<(String, Url)> {
        self.resolve_with(input, explicit, module, web)
    }
    pub(crate) fn resolve_page(
        &self,
        input: &str,
        explicit: Option<&str>,
    ) -> Result<(String, Url)> {
        self.resolve_with(input, explicit, None, page_web)
    }
    fn resolve_with(
        &self,
        input: &str,
        explicit: Option<&str>,
        module: Option<&str>,
        parse: fn(&str) -> Result<Url>,
    ) -> Result<(String, Url)> {
        let p = &self.profile;
        let raw = input.trim();
        if raw.is_empty() || raw.len() > 8192 || raw.chars().any(char::is_control) {
            return Err("invalid-url");
        }
        let template = &p
            .identities
            .iter()
            .find(|i| i.id == explicit.unwrap_or(&p.default_id) && i.enabled)
            .ok_or("unknown-identity")?
            .preferences
            .search;
        if raw.contains('\\') || raw.starts_with('/') || raw.contains('@') && !raw.contains("://") {
            return Err("invalid-url");
        }
        let url = match address_input(raw, parse)? {
            Some(url) => url,
            None => search(template, raw)?,
        };
        let id = select(&p.rules, &p.default_id, explicit, &url, module, |id| {
            p.identities.iter().any(|i| i.id == id && i.enabled)
        })
        .map_err(|_| "choose-identity")?;
        Ok((id.to_owned(), url))
    }
}
