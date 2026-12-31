//! An explicitly configured PTY is a bounded read-only analysis. Preset
//! labels alone do not select a program or elevate the public catalog.
use super::{
    adapters::agent_catalog,
    contract::{ErrorCode, OrchestrationError},
    scheduler::store_err,
    store::OrchestrationStore,
};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    path::{Component, PathBuf},
};

pub(super) const SCOPE: &str = "pty.review";
const PREFIX: &str = "pty:";
const MAX_PRESETS: usize = 37;
type Result<T> = std::result::Result<T, OrchestrationError>;

pub(super) fn denied() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::ScopeDenied, false, "orch.error.ptySessionDenied")
}
pub(super) fn requested(agent: &str) -> bool {
    agent.trim().to_ascii_lowercase().starts_with(PREFIX)
}
pub(super) fn valid_prompt(s: &str) -> bool {
    let trimmed = s.trim();
    if trimmed.is_empty()||s!=trimmed||s.len()>1024
        ||s.starts_with(['/','!','-','>','@',':','#'])
        ||s.chars().any(|c| c.is_control() || matches!(c,'\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{feff}')){
        return false;
    }
    !sensitive(s)
}
pub(super) fn sensitive(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    [
        "-----begin ",
        "sk-ant-",
        "sk-proj-",
        "ghp_",
        "github_pat_",
        "xoxb-",
        "bearer ",
        "lease-",
        "password=",
        "api_key=",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Preset {
    pub id: String,
    pub version: String,
    pub executable: PathBuf,
    pub worker_sha256: String,
    pub cli_sha256: String,
    // Omission must preserve the digest of existing single-input approvals.
    #[serde(
        default,
        deserialize_with = "input_count",
        skip_serializing_if = "Option::is_none"
    )]
    max_inputs: Option<u8>,
    #[serde(
        default,
        deserialize_with = "capture_depth",
        skip_serializing_if = "Option::is_none"
    )]
    capture_bytes: Option<u32>,
}

// An explicit null is not an omitted field. Otherwise a malformed catalog
// could produce the very same binding as an approved one-line deployment.
fn input_count<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<u8>, D::Error> {
    u8::deserialize(d).map(Some)
}

// A host must opt in to this precise bound. Omission keeps the original
// catalog encoding, review digest and 16 KiB chronological tail.
fn capture_depth<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<u32>, D::Error> {
    let bytes = u32::deserialize(d)?;
    if bytes != 65536 {
        return Err(serde::de::Error::custom("invalid terminal capture bound"));
    }
    Ok(Some(bytes))
}
impl Preset {
    pub(super) fn capture(&self) -> bool {
        self.capture_bytes == Some(65536)
    }

    pub(super) fn max_inputs(&self) -> u8 {
        self.max_inputs.unwrap_or(1)
    }

    pub(super) fn binding(&self) -> String {
        digest(&json!(["taomni.pty.program.v1", self]))
    }

    pub(super) fn selector(&self) -> String {
        format!("{PREFIX}{}", self.id)
    }
}

fn digest(value: &Value) -> String {
    hex::encode(Sha256::digest(value.to_string().as_bytes()))
}

fn parse(raw: &str) -> Result<Vec<Preset>> {
    if raw.is_empty() || raw.len() > 64 * 1024 {
        return Err(denied());
    }
    let rows: Vec<Preset> = serde_json::from_str(raw).map_err(|_| denied())?;
    if rows.is_empty() || rows.len() > MAX_PRESETS {
        return Err(denied());
    }
    let catalog = agent_catalog();
    let mut seen = HashSet::new();
    for row in &rows {
        if !(1..=8).contains(&row.max_inputs())
            || !seen.insert(&row.id)
            || !catalog
                .iter()
                .any(|v| v.id == row.id && v.transport == "pty")
            || !(1..=96).contains(&row.version.len())
            || !row.version.as_bytes()[0].is_ascii_alphanumeric()
            || !row
                .version
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b'+'))
            || !row.executable.is_absolute()
            || row.executable.file_name().is_none()
            || row
                .executable
                .components()
                .any(|c| matches!(c, Component::ParentDir | Component::CurDir))
            || row
                .executable
                .to_str()
                .is_none_or(|s| s.len() > 1024 || s.chars().any(char::is_control))
            || row.cli_sha256 != rows[0].cli_sha256
            || row.worker_sha256 == row.cli_sha256
            || [&row.worker_sha256, &row.cli_sha256].iter().any(|s| {
                s.len() != 64
                    || s.bytes().all(|c| c == b'0')
                    || !s
                        .bytes()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            })
        {
            return Err(denied());
        }
    }
    Ok(rows)
}

fn configured() -> Result<Vec<Preset>> {
    if !cfg!(target_os = "linux") {
        return Err(denied());
    }
    #[cfg(test)]
    if let Some(raw) = FIXTURE.with(|s| s.borrow().clone()) {
        return parse(&raw);
    }
    parse(&std::env::var("TAOMNI_ORCH_PTY_CATALOG").map_err(|_| denied())?)
}

#[cfg(test)]
thread_local! {
    pub(super) static FIXTURE:std::cell::RefCell<Option<String>>=const{std::cell::RefCell::new(None)};
}

pub(super) fn target(agent: &str) -> Result<Preset> {
    configured()?
        .into_iter()
        .find(|p| p.selector() == agent)
        .ok_or_else(denied)
}

pub(super) fn projection() -> Vec<Value> {
    let catalog = agent_catalog();
    configured()
        .unwrap_or_default()
        .iter()
        .filter_map(|item| {
            let name = catalog.iter().find(|v| v.id == item.id)?.name;
            let mut entry =
                json!({"id":item.id,"name":name,"version":item.version,"peerRef":item.binding(),"viewport":true});
            if item.capture() {
                entry["captureBytes"] = json!(65536);
            }
            if item.max_inputs() > 1 {
                entry["maxInputs"] = json!(item.max_inputs());
            }
            Some(entry)
        })
        .collect()
}

pub(super) fn plan(agent: &str, prompt: &str, optional: &[String]) -> Result<Option<String>> {
    if !requested(agent) && !optional.iter().any(|s| s == SCOPE) {
        return Ok(None);
    }
    if optional != [SCOPE] || !valid_prompt(prompt) {
        return Err(denied());
    }
    Ok(Some(target(agent)?.binding()))
}

struct Approved {
    task: String,
    run: String,
    agent: String,
    scope: String,
    spec: Value,
    objective: String,
}

impl Approved {
    fn load(store: &OrchestrationStore, task: &str, planned: bool) -> Result<Self> {
        let mut approved=store.conn.query_row(
            "SELECT t.id,t.run_id,t.agent_id,t.requested_scope_json,t.spec_json,r.objective
             FROM tasks t JOIN runs r ON r.id=t.run_id AND r.state='active' AND r.lead_agent=t.agent_id
             WHERE t.id=?1 AND t.parent_task_id IS NULL AND t.role='worker'
               AND json_extract(t.spec_json,'$.planOnly')=?2
               AND NOT EXISTS(SELECT 1 FROM tasks other WHERE other.run_id=t.run_id AND other.id<>t.id)",
            params![task,planned],|r|Ok(Self{
                task:r.get(0)?,run:r.get(1)?,agent:r.get(2)?,scope:r.get(3)?,
                spec:Value::String(r.get(4)?),objective:r.get(5)?,
            })).map_err(|_|denied())?;
        approved.spec = serde_json::from_str(approved.spec.as_str().ok_or_else(denied)?)
            .map_err(|_| denied())?;
        let scopes: Vec<String> = serde_json::from_str(&approved.scope).map_err(|_| denied())?;
        if scopes.len() != 2
            || !scopes.iter().any(|s| s == "worktree:read")
            || !scopes.iter().any(|s| s == SCOPE)
            || approved.spec["phase"] != "analyze"
            || approved.spec["objective"] != approved.objective
            || !valid_prompt(&approved.objective)
            || approved.spec["ptyPeerRef"] != target(&approved.agent)?.binding()
            || approved.spec.get("modelId").is_some()
            || approved.spec["turnMode"] == "strict"
        {
            return Err(denied());
        }
        Ok(approved)
    }

    fn receipt(&self, store: &OrchestrationStore) -> String {
        digest(&json!([
            "taomni.pty.plan.v1",
            store.generation(),
            self.run,
            self.task,
            self.agent,
            self.spec["ptyPeerRef"],
            self.scope,
            self.objective
        ]))
    }
}

pub(super) fn remember(
    store: &OrchestrationStore,
    agent: &str,
    run: &str,
    planned: &[String],
    scope: Option<&[String]>,
    now: i64,
) -> Result<()> {
    if !requested(agent) {
        return if scope.is_some_and(|s| s.iter().any(|v| v == SCOPE)) {
            Err(denied())
        } else {
            Ok(())
        };
    }
    let [task] = planned else {
        return Err(denied());
    };
    let value = Approved::load(store, task, true)?;
    if value.agent != agent || value.run != run || scope.is_none() {
        return Err(denied());
    }
    store.conn.execute(
        "INSERT INTO settings(key,value_json,updated_at) VALUES('pty.plan.v1.'||?1,json_quote(?2),?3)",
        params![task,value.receipt(store),now]).map_err(|e|store_err("bind reviewed PTY plan",e))?;
    Ok(())
}

pub(super) fn check(store: &OrchestrationStore, task: &str, agent: &str) -> Result<String> {
    let approved = Approved::load(store, task, false)?;
    let current:bool=store.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM settings WHERE key='pty.plan.v1.'||?1 AND value_json=json_quote(?2))",
        params![task,approved.receipt(store)],|r|r.get(0)).map_err(|_|denied())?;
    if !current || approved.agent != agent {
        return Err(denied());
    }
    Ok(approved.objective)
}
