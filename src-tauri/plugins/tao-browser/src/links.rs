//! Core-only, bounded handoff. A queue entry cannot survive a host restart,
//! settings change or expiry. Neither URL nor operation ID is serialized to disk.
use crate::profile::{Settings, web};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Open {
    request_id: String,
    url: String,
    source: String,
    source_module_id: Option<String>,
    source_window: String,
    #[serde(default)]
    stage_review: bool,
    expires_at_ms: u64,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Claim {
    operation_id: String,
}
struct Pending {
    identity: String,
    address: String,
    deadline: Instant,
    expires_at_ms: u64,
    revision: u64,
}
#[derive(Default)]
pub(crate) struct Inbox {
    entries: HashMap<String, Pending>,
    used: HashMap<String, Instant>,
}

fn millis() -> Result<u64, &'static str> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "clock")?
        .as_millis()
        .try_into()
        .map_err(|_| "clock")
}
impl Inbox {
    pub fn open(
        &mut self,
        value: Value,
        settings: &Settings,
        revision: u64,
        reviewed: impl FnOnce(&str) -> bool,
    ) -> Result<Value, &'static str> {
        let proposal: Open = serde_json::from_value(value).map_err(|_| "invalid-request")?;
        let now = Instant::now();
        self.entries
            .retain(|_, e| e.deadline > now && e.revision == revision);
        self.used.retain(|_, deadline| *deadline > now);
        let remaining = proposal.expires_at_ms.saturating_sub(millis()?);
        if !(1..=30_000).contains(&remaining) {
            return Err("expired");
        }
        if self.entries.len() >= 32 || self.used.len() >= 128 {
            return Err("busy");
        }
        if self.used.contains_key(&proposal.request_id)
            || [
                &proposal.request_id,
                &proposal.source_window,
                &proposal.source,
            ]
            .iter()
            .any(|v| v.is_empty() || v.len() > 128 || v.chars().any(char::is_control))
            || matches!(proposal.source.as_str(), "signed-module" | "mail")
                != proposal.source_module_id.is_some()
            || (proposal.source == "mail"
                && proposal.source_module_id.as_deref() != Some("taomni-plugin-mail"))
        {
            return Err("denied");
        }
        let url = web(&proposal.url)?;
        let (identity, address) =
            settings.resolve(url.as_str(), None, proposal.source_module_id.as_deref())?;
        // Only the new Core can ask for an address to be staged for the
        // workspace's normal review dialog. This never creates a page ticket,
        // marks a route accepted, or activates a network service.
        let accepted = reviewed(&identity);
        if !accepted && !proposal.stage_review {
            return Ok(json!({"status":"reviewRequired", "requestId":proposal.request_id}));
        }
        let deadline = now + Duration::from_millis(remaining);
        let id = Uuid::new_v4().to_string();
        self.entries.insert(
            id.clone(),
            Pending {
                identity,
                address: address.to_string(),
                deadline,
                expires_at_ms: proposal.expires_at_ms,
                revision,
            },
        );
        self.used.insert(proposal.request_id.clone(), deadline);
        let status = if accepted {
            "accepted"
        } else {
            "stagedForReview"
        };
        Ok(json!({"status":status,"operationId":id,"requestId":proposal.request_id}))
    }
    pub fn claim(&mut self, value: Value, revision: u64) -> Result<Value, &'static str> {
        let claim: Claim = serde_json::from_value(value).map_err(|_| "invalid-request")?;
        let p = self.entries.remove(&claim.operation_id).ok_or("expired")?;
        if p.deadline <= Instant::now() || p.revision != revision || p.expires_at_ms <= millis()? {
            return Err("expired");
        }
        Ok(json!({"identityId":p.identity,"address":p.address,"revision":revision}))
    }
}
