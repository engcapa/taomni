//! The Core build owns the pins, source URLs and redirect allowlist.
use super::{Result, denied};
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Model {
    pub id: String,
    pub repo: String,
    pub revision: String,
    pub filename: String,
    pub bytes: u64,
    pub sha256: String,
}

impl Model {
    pub(super) fn url(&self) -> String {
        format!(
            "https://huggingface.co/{}/resolve/{}/{}",
            self.repo, self.revision, self.filename
        )
    }
    pub(super) fn valid(&self) -> bool {
        let hex = |s: &str, n| {
            s.len() == n
                && s.bytes()
                    .all(|c| c.is_ascii_digit() || matches!(c, b'a'..=b'f'))
                && s.bytes().any(|c| c != b'0')
        };
        let component = |s: &str| {
            !s.is_empty()
                && s.len() <= 96
                && !s.starts_with('.')
                && !s.contains("..")
                && s.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
        };
        hex(&self.revision, 40)
            && hex(&self.sha256, 64)
            && (1..=8 * 1024 * 1024 * 1024).contains(&self.bytes)
            && component(&self.id)
            && self.repo.strip_prefix("Qwen/").is_some_and(component)
            && component(&self.filename)
            && self.filename.ends_with(".gguf")
    }
}

pub(super) fn models() -> Result<&'static [Model]> {
    static CATALOG: LazyLock<Option<Vec<Model>>> = LazyLock::new(|| {
        let models: Vec<Model> = serde_json::from_str(include_str!("catalog.json")).ok()?;
        if models.is_empty()
            || models.len() > 8
            || models.iter().enumerate().any(|(i, m)| {
                !m.valid()
                    || models[..i]
                        .iter()
                        .any(|a| a.id == m.id || a.sha256 == m.sha256)
            })
        {
            return None;
        }
        Some(models)
    });
    CATALOG.as_deref().ok_or_else(denied)
}

pub(super) fn find(id: &str) -> Result<&'static Model> {
    models()?.iter().find(|m| m.id == id).ok_or_else(denied)
}

pub(super) fn redirect(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
        && matches!(
            url.host_str(),
            Some("us.aws.cdn.hf.co" | "cas-bridge.xethub.hf.co")
        )
        && url.path().starts_with("/xet-bridge-us/")
}
