//! Pure browser identity routing policy, independent of native engines and the renderer.
pub mod address_space;
pub mod browser_web;
pub mod change_review;
pub mod flow;
pub mod launch;
pub mod media;
pub mod module_grants;
pub mod portable;
pub mod portable_mapping;
pub mod proxy_challenge;
pub mod proxy_endpoint;
pub mod public_web;
pub mod startup;
pub mod windows_release;
use serde::{Deserialize, Serialize};
use url::{Host, Url};

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum RouteSelector {
    ExactHost { authority: String },
    Subdomain { suffix: String },
    Module { module_id: String },
}
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RouteRule {
    pub id: String,
    pub selector: RouteSelector,
    pub identity_id: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteError {
    Invalid,
    Choose,
}
fn invalid() -> RouteError {
    RouteError::Invalid
}
fn host(url: &Url) -> Result<String, RouteError> {
    match url.host().ok_or_else(invalid)? {
        Host::Domain(d) => Ok(d.trim_end_matches('.').to_ascii_lowercase()),
        Host::Ipv4(v) => Ok(v.to_string()),
        Host::Ipv6(v) => Ok(format!("[{v}]")),
    }
}
fn authority(raw: &str) -> Result<(String, Option<u16>), RouteError> {
    let s = raw.trim();
    if s.is_empty()
        || s.len() > 300
        || s.chars()
            .any(|c| c.is_control() || c.is_whitespace() || "/@?#\\%*".contains(c))
    {
        return Err(invalid());
    }
    // A neutral non-special scheme retains explicit default HTTP(S) ports;
    // canonicalize the host separately with the URL standard's IDNA parser.
    let (hostname, port) = if s.starts_with('[') {
        let close = s.find(']').ok_or_else(invalid)?;
        (&s[..=close], &s[close + 1..])
    } else if let Some((name, _)) = s.rsplit_once(':') {
        (name, &s[name.len()..])
    } else {
        (s, "")
    };
    let port = if port.is_empty() {
        None
    } else {
        Some(
            port.strip_prefix(':')
                .and_then(|p| p.parse::<u16>().ok())
                .filter(|p| *p > 0)
                .ok_or_else(invalid)?,
        )
    };
    let url = Url::parse(&format!("https://{hostname}/")).map_err(|_| invalid())?;
    let parsed = host(&url)?;
    if parsed.is_empty() {
        return Err(invalid());
    }
    Ok((parsed, port))
}
pub fn normalize(selector: &RouteSelector) -> Result<RouteSelector, RouteError> {
    match selector {
        RouteSelector::ExactHost { authority: raw } => {
            let (h, p) = authority(raw)?;
            Ok(RouteSelector::ExactHost {
                authority: p.map_or_else(|| h.clone(), |p| format!("{h}:{p}")),
            })
        }
        RouteSelector::Subdomain { suffix } => {
            let (h, p) = authority(suffix)?;
            if p.is_some()
                || h.starts_with('[')
                || h.parse::<std::net::IpAddr>().is_ok()
                || !h.contains('.')
            {
                return Err(invalid());
            }
            Ok(RouteSelector::Subdomain { suffix: h })
        }
        RouteSelector::Module { module_id } => {
            let s = module_id.trim();
            let slug = s.strip_prefix("taomni-plugin-").ok_or_else(invalid)?;
            if slug.is_empty()
                || slug.len() > 90
                || !slug.split('-').all(|part| {
                    !part.is_empty()
                        && part
                            .bytes()
                            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
                })
            {
                return Err(invalid());
            }
            Ok(RouteSelector::Module {
                module_id: s.into(),
            })
        }
    }
}
pub fn select<'a>(
    rules: &'a [RouteRule],
    default: &'a str,
    explicit: Option<&'a str>,
    url: &Url,
    verified_module: Option<&str>,
    active: impl Fn(&str) -> bool,
) -> Result<&'a str, RouteError> {
    if !matches!(url.scheme(), "https" | "http")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(RouteError::Invalid);
    }
    let hostname = host(url)?;
    let port = url.port_or_known_default();
    let target = if let Some(id) = explicit {
        id
    } else {
        rules
            .iter()
            .filter_map(|r| {
                let score = match &r.selector {
                    RouteSelector::ExactHost { authority: a } => {
                        let (h, p) = authority(a).ok()?;
                        if h != hostname || p.is_some() && p != port {
                            return None;
                        }
                        (if p.is_some() { 4 } else { 3 }, 0)
                    }
                    RouteSelector::Subdomain { suffix } => {
                        if !hostname
                            .strip_suffix(suffix.as_str())
                            .is_some_and(|prefix| prefix.ends_with('.'))
                        {
                            return None;
                        }
                        (2, suffix.len())
                    }
                    RouteSelector::Module { module_id } => {
                        if Some(module_id.as_str()) != verified_module {
                            return None;
                        }
                        (1, 0)
                    }
                };
                Some((score, r))
            })
            .max_by_key(|(score, _)| *score)
            .map(|(_, r)| r.identity_id.as_str())
            .unwrap_or(default)
    };
    if active(target) {
        Ok(target)
    } else {
        Err(RouteError::Choose)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn exact(a: &str) -> RouteSelector {
        RouteSelector::ExactHost {
            authority: a.into(),
        }
    }
    fn rule(id: &str, s: RouteSelector) -> RouteRule {
        RouteRule {
            id: format!("r{id}"),
            selector: normalize(&s).unwrap(),
            identity_id: id.into(),
        }
    }
    #[test]
    fn canonical_authorities_preserve_ports_and_internationalized_names() {
        assert_eq!(
            normalize(&exact("BÜCHER.Example.:443")).unwrap(),
            exact("xn--bcher-kva.example:443")
        );
        assert_eq!(
            normalize(&exact("[::1]:8443")).unwrap(),
            exact("[::1]:8443")
        );
    }
    #[test]
    fn labels_not_suffix_text_and_explicit_ports_determine_precedence() {
        let rs = vec![
            rule(
                "module",
                RouteSelector::Module {
                    module_id: "taomni-plugin-mail".into(),
                },
            ),
            rule(
                "parent",
                RouteSelector::Subdomain {
                    suffix: "a.example".into(),
                },
            ),
            rule(
                "child",
                RouteSelector::Subdomain {
                    suffix: "x.a.example".into(),
                },
            ),
            rule("host", exact("v.x.a.example")),
            rule("port", exact("v.x.a.example:443")),
        ];
        for (u, want) in [
            ("https://v.x.a.example/", "port"),
            ("http://v.x.a.example/", "host"),
            ("https://b.x.a.example/", "child"),
            ("https://x.a.example/", "parent"),
            ("https://bada.example/", "module"),
        ] {
            assert_eq!(
                select(
                    &rs,
                    "default",
                    None,
                    &Url::parse(u).unwrap(),
                    Some("taomni-plugin-mail"),
                    |_| true
                )
                .unwrap(),
                want
            );
        }
    }
    #[test]
    fn disabled_or_deleted_winner_does_not_select_a_less_specific_rule() {
        let r = [rule("deleted", exact("a.example"))];
        let u = Url::parse("https://a.example").unwrap();
        assert_eq!(
            select(&r, "default", None, &u, None, |id| id != "deleted"),
            Err(RouteError::Choose)
        );
        assert_eq!(
            select(&r, "default", Some("explicit"), &u, None, |_| true),
            Ok("explicit")
        );
    }
    #[test]
    fn invalid_authorities_and_untrusted_schemes_never_match() {
        for a in [
            "x/a",
            "x@a",
            "a:0",
            "a:65537",
            "a:",
            "*.example",
            "a#x",
            "a?b",
        ] {
            assert!(normalize(&exact(a)).is_err());
        }
        for u in ["file:///tmp/x", "https://name@a.example/"] {
            assert_eq!(
                select(&[], "default", None, &Url::parse(u).unwrap(), None, |_| {
                    true
                }),
                Err(RouteError::Invalid)
            );
        }
    }
}

pub mod clear_scope;
pub mod protocol;
pub mod site_permissions;
