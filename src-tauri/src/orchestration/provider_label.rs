//! Shared spelling rules for external actors and accounting. A protocol name
//! alone cannot select an unregistered implementation. PTY presets are resolved
//! separately from their signed host configuration and never inferred here.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Route {
    Claude,
    Codex,
    Gemini,
    AcpV2,
}

impl Route {
    pub(super) fn provider(self) -> &'static str {
        match self {
            Self::Claude => "claude-code",
            Self::Codex => "codex",
            // A shared accounting family does not make the peers interchangeable.
            Self::Gemini | Self::AcpV2 => "acp",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Rejection {
    Invalid,
    Unavailable,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Target<'a> {
    pub route: Route,
    pub model: Option<&'a str>,
}

// Model strings are forwarded as individual arguments or protocol fields.
// Permit custom model identifiers including namespaces, versions and revision
// delimiters. Do not accept an empty slot, an option or an invisible separator.
fn model_id(s: &str) -> Result<&str, Rejection> {
    let s = s.trim();
    if s.is_empty()
        || s.starts_with('-')
        || s.chars().any(|c| {
            c.is_whitespace()
                || c.is_control()
                || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
        })
    {
        Err(Rejection::Invalid)
    } else {
        Ok(s)
    }
}

fn family(name: &str, prefix: &str) -> bool {
    let Some(rest) = name.strip_prefix(prefix) else {
        return false;
    };
    rest.is_empty()
        || rest.strip_prefix('-').is_some_and(|v| !v.is_empty())
        || rest
            .strip_prefix('.')
            .is_some_and(|v| v.as_bytes().first().is_some_and(u8::is_ascii_digit))
}

pub(super) fn parse<'a>(raw: &'a str, explicit: Option<&'a str>) -> Result<Target<'a>, Rejection> {
    let id = raw.trim();
    let lower = id.to_ascii_lowercase();
    let (route, inferred) = if lower == "acp-v2" || lower.starts_with("acp-v2:") {
        let model = id
            .split_once(':')
            .map(|(_, value)| model_id(value))
            .transpose()?;
        (Route::AcpV2, model)
    } else if matches!(lower.as_str(), "acp-v1" | "acp v1") {
        (Route::Gemini, None)
    } else if lower.starts_with("acp-v") || lower.starts_with("acp v") {
        return Err(Rejection::Unavailable);
    } else if let Some((provider, value)) = id.split_once(':') {
        let route = match provider.trim().to_ascii_lowercase().as_str() {
            "claude" | "claude-code" | "claude code" => Route::Claude,
            "codex" | "openai-codex" => Route::Codex,
            "acp" | "gemini" => Route::Gemini,
            _ => return Err(Rejection::Invalid),
        };
        (route, Some(model_id(value)?))
    } else {
        let lower = lower.as_str();
        let named = |prefix: &str| lower.strip_prefix(prefix).is_some_and(|s| !s.is_empty());
        match lower {
            "claude code" | "claude-code" | "claude" => (Route::Claude, None),
            "codex" | "openai codex" => (Route::Codex, None),
            "acp" | "acp-gemini" | "acp · gemini" | "gemini" => (Route::Gemini, None),
            _ if named("claude-") => (Route::Claude, Some(model_id(id)?)),
            _ if named("codex-") || ["gpt-5", "o3", "o4"].iter().any(|p| family(lower, p)) => {
                (Route::Codex, Some(model_id(id)?))
            }
            _ if named("gemini-") => (Route::Gemini, Some(model_id(id)?)),
            _ => return Err(Rejection::Invalid),
        }
    };
    let preferred = explicit
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(model_id)
        .transpose()?;
    Ok(Target {
        route,
        model: preferred.or(inferred),
    })
}

/// These are personal API plans. Neither a PTY label nor a generic ACP
/// name is sufficient to select a signed gateway or a paid identity.
pub(super) fn owner_provider(agent: &str) -> Option<&'static str> {
    match agent {
        "ACP · Gemini" => Some("google-gemini"),
        "DeepSeek API" => Some("deepseek"),
        _ => None,
    }
}

pub(super) fn owner_agent(provider: &str) -> Option<&'static str> {
    match provider {
        "google-gemini" => Some("ACP · Gemini"),
        "deepseek" => Some("DeepSeek API"),
        _ => None,
    }
}

pub(super) fn canonical(raw: &str) -> String {
    if raw.trim().eq_ignore_ascii_case("DeepSeek API") {
        return "deepseek".into();
    }
    match parse(raw, None) {
        Ok(target) => target.route.provider().to_owned(),
        Err(_) if raw.trim().eq_ignore_ascii_case("openai-codex") => "codex".into(),
        Err(_) if raw.trim().is_empty() => "unknown".into(),
        Err(_) => raw.trim().to_ascii_lowercase(),
    }
}

/// A spelling accepted by the old prefix classifier may already be a policy
/// key. Continue to enforce such ceilings conservatively. This fallback must
/// never authorize a launch, identify an account, or reconcile a usage row.
pub(super) fn policy_covers(provider: &str, source: &str) -> bool {
    if canonical(source) == provider {
        return true;
    }
    let old = source.trim().to_ascii_lowercase();
    let prefixes: &[&str] = match provider {
        "acp" => &["acp ", "acp-", "acp:", "gemini-"],
        "codex" => &["codex-", "codex:", "gpt-5", "o3", "o4"],
        "claude-code" => &["claude-", "claude:"],
        _ => return false,
    };
    prefixes.iter().any(|prefix| old.starts_with(prefix))
}

#[cfg(test)]
#[path = "provider_label_tests.rs"]
mod tests;
