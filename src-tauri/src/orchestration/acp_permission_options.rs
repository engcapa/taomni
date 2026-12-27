//! ACP option IDs are opaque. Only the protocol's explicit one-shot kinds
//! may be selected by the Fleet's per-request human approval bridge.
use super::contract::{ErrorCode, OrchestrationError};
use serde_json::Value;
use std::collections::HashSet;

#[derive(Debug, Clone)]
pub(super) struct Options(Vec<(String, String)>);

impl Options {
    pub(super) fn parse(value: &Value) -> Option<Self> {
        let mut seen = HashSet::new();
        let mut options = Vec::new();
        let array = value.as_array()?;
        if array.is_empty() || array.len() > 64 {
            return None;
        }
        for option in array {
            let id = option["optionId"].as_str()?.to_owned();
            let kind = option["kind"].as_str()?.to_owned();
            if id.is_empty() || id.len() > 256 || !seen.insert(id.clone()) {
                return None;
            }
            options.push((id, kind));
        }
        Some(Self(options))
    }

    pub(super) fn ids(&self) -> Vec<String> {
        self.0.iter().map(|(id, _)| id.clone()).collect()
    }

    pub(super) fn once(&self, allow: bool) -> Option<&str> {
        let kind = if allow { "allow_once" } else { "reject_once" };
        let mut matches = self.0.iter().filter(|(_, actual)| actual == kind);
        let id = &matches.next()?.0;
        matches.next().is_none().then_some(id.as_str())
    }

    pub(super) fn verify(&self, id: &str) -> Result<(), OrchestrationError> {
        if [self.once(true), self.once(false)].contains(&Some(id)) {
            return Ok(());
        }
        Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.acpAutoAllowAlwaysDenied",
        ))
    }
}

#[test]
fn opaque_ids_are_selected_by_kind_not_by_name_or_array_position() {
    let options = Options::parse(&serde_json::json!([
        {"optionId":"allow_once","kind":"allow_always"},
        {"optionId":"ask-47","kind":"allow_once"},
        {"optionId":"no-12","kind":"reject_once"}
    ]))
    .unwrap();
    assert_eq!(options.once(true), Some("ask-47"));
    assert_eq!(options.once(false), Some("no-12"));
    assert!(options.verify("allow_once").is_err());
    assert!(Options::parse(&serde_json::json!([{"optionId":"x","kind":"allow_once"},{"optionId":"x","kind":"reject_once"}])).is_none());
    let ambiguous = Options::parse(&serde_json::json!([{"optionId":"x","kind":"allow_once"},{"optionId":"y","kind":"allow_once"}])).unwrap();
    assert_eq!(ambiguous.once(true), None);
}
