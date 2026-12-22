//! Display/retention policy for the pre-existing external-handler allowlist.
//! No function here launches a program, resolves a handler, or accepts a new
//! scheme. A persistent allow is never permission for a compound deep link.
use serde::Serialize;
use url::Url;
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Details {
    pub scheme: String,
    pub target: String,
    pub application: Option<String>,
    pub can_remember: bool,
}
fn unsafe_char(c: char) -> bool {
    c.is_control()
        || c.is_whitespace()
        || matches!(c,'"'|'\''|'\\'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
}
pub fn inspect(uri: &str, original: bool) -> Option<Details> {
    if uri.len() > 4096 || uri.chars().any(unsafe_char) {
        return None;
    }
    let lower = uri.to_ascii_lowercase();
    if (0..32).any(|b| lower.contains(&format!("%{b:02x}"))) || lower.contains("%7f") {
        return None;
    }
    let url = Url::parse(uri).ok()?;
    let scheme = url.scheme();
    if !matches!(
        scheme,
        "mailto" | "tel" | "zoommtg" | "weixin" | "dingtalk" | "vscode"
    ) {
        return None;
    }
    let part = url.path();
    let no_extras = url.host().is_none() && url.query().is_none() && url.fragment().is_none();
    let simple = match scheme {
        "mailto" => part.split_once('@').is_some_and(|(a, b)| {
            !a.is_empty()
                && !b.is_empty()
                && !b.contains('@')
                && a.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._+-".contains(&c))
                && b.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b".-".contains(&c))
        }),
        "tel" => {
            part.bytes().any(|c| c.is_ascii_digit())
                && part
                    .bytes()
                    .all(|c| c.is_ascii_digit() || b"()+.-".contains(&c))
        }
        _ => false,
    };
    let target = if simple {
        format!(
            "{scheme}:{}{}",
            part.chars().take(240).collect::<String>(),
            if no_extras { "" } else { " […]" }
        )
    } else if let Some(host) = url.host_str() {
        format!(
            "{scheme}://{}{}",
            host.chars().take(180).collect::<String>(),
            if url.path().is_empty() && url.query().is_none() && url.fragment().is_none() {
                ""
            } else {
                "/[…]"
            }
        )
    } else {
        format!("{scheme}:[…]")
    };
    Some(Details {
        scheme: scheme.into(),
        target,
        application: None,
        can_remember: original && simple && no_extras,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_scheme_and_simple_native_request_only() {
        for t in ["mailto:qa@example.com", "tel:+12025550123"] {
            assert!(inspect(t, true).unwrap().can_remember);
            assert!(!inspect(t, false).unwrap().can_remember)
        }
        for t in [
            "mailto:qa@example.com?subject=private",
            "tel:123;ext=5",
            "vscode://editor/file",
            "weixin://app/opaque",
        ] {
            assert!(!inspect(t, true).unwrap().can_remember)
        }
        assert!(inspect("file:///tmp/report", true).is_none())
    }
    #[test]
    fn display_omits_confidential_parameters_even_after_expand() {
        for t in [
            "mailto:qa@example.com?body=private",
            "weixin://name:private@site/private?value=private#private",
            "dingtalk:private",
        ] {
            assert!(!inspect(t, true).unwrap().target.contains("private"))
        }
        assert!(inspect("mailto:a%0d%0ab", true).is_none());
    }
}
