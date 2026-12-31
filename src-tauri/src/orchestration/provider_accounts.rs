//! Owner-selected, externally provisioned identities. The renderer never
//! chooses a path or supplies a credential, and a change does not rewrite
//! the identity held by an existing dispatch or scheduled occurrence.
use super::{
    billing_admission::{Login, instance_key},
    billing_identity::invalid,
    contract::{ErrorCode, OrchestrationError},
    provider_home::{SignedLogin, login_identity},
    provider_private::private_directory,
    scheduler::store_err,
    service::OrchestrationService,
    store::{OrchestrationStore, now_ms},
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

mod evidence;
mod recheck;
mod rotation;
mod series;
mod upcoming;
pub(super) use rotation::{due, lineage};

type Result<T> = std::result::Result<T, OrchestrationError>;
pub(crate) const COMMAND: &str = "orchestration_provider_accounts";
const MAX_SLOTS: usize = 32;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    profile: String,
    revision: String,
    login: Login,
    #[serde(default)]
    suspended: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rotation: Option<rotation::Rollover>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    generation: String,
    provider: String,
    #[serde(default)]
    activate: Option<Activation>,
    #[serde(default)]
    rotate: Option<rotation::Decision>,
    #[serde(default)]
    recheck: Option<recheck::Decision>,
    #[serde(default)]
    evidence: Option<evidence::Query>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Activation {
    slot_ref: String,
    review: String,
    confirmed: bool,
}

pub(super) fn valid_slot(slot: &str) -> bool {
    !slot.is_empty()
        && slot.len() <= 64
        && slot
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

fn key(provider: &str) -> String {
    format!("provider.choice.v1.{provider}")
}

fn chosen(store: &OrchestrationStore, provider: &str) -> Result<Option<Selection>> {
    let raw: Option<String> = store
        .conn
        .query_row(
            "SELECT value_json FROM settings WHERE key=?1",
            [key(provider)],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| store_err("read selected provider identity", e))?;
    raw.map(|v| serde_json::from_str(&v).map_err(|_| invalid()))
        .transpose()
}

fn verified(
    store: &OrchestrationStore,
    profile: &Path,
    provider: &str,
    slot: Option<&str>,
    now: i64,
) -> Result<Option<Login>> {
    Ok(signed(store, profile, provider, slot, now)?.map(|entry| entry.login))
}

fn signed(
    store: &OrchestrationStore,
    profile: &Path,
    provider: &str,
    slot: Option<&str>,
    now: i64,
) -> Result<Option<SignedLogin>> {
    let Some(entry) = login_identity(profile, provider, slot, now)? else {
        return if slot.is_none() {
            Ok(None)
        } else {
            Err(invalid())
        };
    };
    admissible(store, &entry)?;
    Ok(Some(entry))
}

fn admissible(store: &OrchestrationStore, entry: &SignedLogin) -> Result<()> {
    let login = &entry.login;
    store.check_login_generation(&login.identity)?;
    store.check_login_witness(&login.identity, &login.witness)?;
    if super::model_gateway::reserved_slot(login.slot.as_deref()) {
        store.verify_charge_issuer(&login.identity)?;
    }
    Ok(())
}

pub(super) fn login_for(
    store: &OrchestrationStore,
    profile: &Path,
    provider: &str,
    existing: Option<&str>,
    now: i64,
) -> Result<Option<Login>> {
    if let Some(dispatch) = existing {
        // Pre-selection dispatches used the legacy location. A dispatch with
        // no signed pin may not be silently upgraded to a newly signed seed.
        let (pinned, name): (bool, Option<String>) = store
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM dispatch_billing_pins WHERE dispatch_id=?1),
                    (SELECT value_json FROM settings WHERE key='provider.slot.v1.'||?1)",
                [dispatch],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(|e| store_err("resolve dispatch account location", e))?;
        let slot: Option<String> = name
            .map(|v| serde_json::from_str(&v).map_err(|_| invalid()))
            .transpose()?;
        let login = verified(store, profile, provider, slot.as_deref(), now)?;
        if pinned != login.is_some() {
            return Err(invalid());
        }
        store.check_billing_pin(dispatch, login.as_ref().map(|l| &l.identity))?;
        return Ok(login);
    }
    let Some(selection) = chosen(store, provider)? else {
        return verified(store, profile, provider, None, now);
    };
    if selection.suspended
        || selection.profile != store.generation()
        || selection.login.identity.provider != provider
    {
        return Err(invalid());
    }
    let login = verified(
        store,
        profile,
        provider,
        selection.login.slot.as_deref(),
        now,
    )?
    .ok_or_else(invalid)?;
    if login != selection.login {
        return Err(invalid());
    }
    Ok(Some(login))
}

// A sealed login can be selected more than once. Sharing a previous answer
// belongs to one explicit selection and cannot survive an A -> B -> A change.
#[cfg(target_os = "linux")]
pub(super) fn reviewed_choice(store: &OrchestrationStore, login: &Login) -> Result<String> {
    let choice = chosen(store, &login.identity.provider)?.ok_or_else(invalid)?;
    if choice.profile != store.generation()
        || choice.suspended
        || choice.login != *login
        || !uuid::Uuid::parse_str(&choice.revision)
            .is_ok_and(|id| id.get_version_num() == 4 && id.to_string() == choice.revision)
    {
        return Err(invalid());
    }
    Ok(hash(&json!(["taomni.provider.choice.review.v1", choice])))
}

fn available(profile: &Path, provider: &str) -> Result<Vec<Option<String>>> {
    let root = profile.join("provider-login");
    let dir = root.join(provider);
    let accounts = dir.join("accounts");
    let mut slots = vec![None];
    for path in [&root, &dir, &accounts] {
        match path.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(slots),
            Err(_) => return Err(invalid()),
            Ok(_) => private_directory(path)?,
        }
    }
    for entry in fs::read_dir(accounts).map_err(|_| invalid())? {
        let entry = entry.map_err(|_| invalid())?;
        let slot = entry.file_name().into_string().map_err(|_| invalid())?;
        if slots.len() > MAX_SLOTS || !valid_slot(&slot) {
            return Err(invalid());
        }
        slots.push(Some(slot));
    }
    slots.sort();
    Ok(slots)
}

struct Inventory {
    response: Value,
    choices: Vec<(String, SignedLogin)>,
    upcoming: upcoming::Candidates,
}

fn hash(value: &Value) -> String {
    hex::encode(Sha256::digest(value.to_string()))
}

fn inventory(
    service: &OrchestrationService,
    store: &OrchestrationStore,
    epoch: u64,
    req: &Request,
    now: i64,
) -> Result<Inventory> {
    if service.vault_epoch() != epoch
        || service.is_vault_locked()
        || store.generation() != req.generation
    {
        return Err(invalid());
    }
    let profile = service.data_dir().ok_or_else(invalid)?;
    let provider = req.provider.as_str();
    let prior = chosen(store, provider)?;
    let mut choices = Vec::new();
    let mut items = Vec::new();
    let mut rejected = Vec::new();
    let mut active = false;
    for slot in available(profile, provider)? {
        if service.vault_epoch() != epoch || service.is_vault_locked() {
            return Err(invalid());
        }
        let entry = match signed(store, profile, provider, slot.as_deref(), now) {
            Ok(Some(entry)) => entry,
            Ok(None) => continue,
            Err(_) => {
                rejected.push(slot);
                continue;
            }
        };
        let login = &entry.login;
        let selected = match &prior {
            None => slot.is_none(),
            Some(p) => !p.suspended && p.profile == req.generation && login == &p.login,
        };
        active |= selected;
        let id = &login.identity;
        let slot_ref = hash(&json!(["taomni.account.slot.v1", req.generation, login]));
        let instance = hash(&json!([req.generation, provider, id.issuer, id.instance]));
        let limit = if super::model_gateway::reserved_slot(login.slot.as_deref()) {
            Some(super::model_gateway::limits::Scope::new(login)?.project(store, service, now)?)
        } else {
            None
        };
        items.push(json!({
            "slotRef":slot_ref,"active":selected,
            "accountAlias":id.account_alias(&req.generation),"instanceAlias":&instance[..16],
            "credentialGeneration":id.generation.to_string(),
            "modelBroker":super::model_gateway::reserved_slot(login.slot.as_deref()),
            "ceiling":login.ceiling,"limit":limit,
        }));
        choices.push((slot_ref, entry));
    }
    let mut rotation = rotation::project(&prior, &choices, &mut items, &req.generation);
    let current = items
        .iter()
        .position(|row| row["active"] == true)
        .map(|index| &choices[index].1);
    let upcoming = upcoming::Candidates::inspect(
        service,
        store,
        epoch,
        profile,
        current,
        &rejected,
        now,
        &mut rotation,
    )?;
    let rejected = rejected
        .len()
        .checked_sub(upcoming.count())
        .ok_or_else(invalid)?;
    let windows = upcoming.project(&rotation);
    let series = upcoming.propose(&rotation);
    let review = hash(&json!([
        "taomni.account.review.v1",
        service.instance_id(),
        epoch,
        req.generation,
        provider,
        prior,
        rotation,
        items,
        windows,
        series,
        rejected
    ]));
    let mut response = json!({
        "provider":provider,"generation":req.generation,"items":items,"review":review,
        "requiresSelection":prior.is_some()&&!active,"unavailable":rejected,"rotation":rotation
    });
    if let Some(sequence) = series {
        response["windowSeries"] = json!(sequence);
    }
    if !windows.is_empty() {
        response["nextWindows"] = json!(windows);
    }
    Ok(Inventory {
        response,
        choices,
        upcoming,
    })
}

pub(crate) fn execute(
    service: &OrchestrationService,
    window: &str,
    epoch: u64,
    req: Request,
) -> Result<Value> {
    if window != "main"
        || !service.is_primary_writer()
        || service.generation() != req.generation
        || !matches!(
            req.provider.as_str(),
            "claude-code" | "codex" | "google-gemini" | "deepseek"
        )
    {
        return Err(invalid());
    }
    let result = if let Some(query) = req.evidence.as_ref() {
        if req.recheck.is_some() || req.rotate.is_some() || req.activate.is_some() {
            return Err(invalid());
        }
        evidence::read(service, epoch, &req, query)?
    } else if let Some(decision) = req.recheck.as_ref() {
        if req.activate.is_some() || req.rotate.is_some() {
            return Err(invalid());
        }
        service.commit_admitted(COMMAND, epoch, |store| {
            recheck::decide(service, store, epoch, &req, decision)
        })?
    } else if let Some(decision) = req.rotate.as_ref() {
        if req.activate.is_some() {
            return Err(invalid());
        }
        service.commit_admitted(COMMAND, epoch, |store| {
            rotation::decide(service, store, epoch, &req, decision)
        })?
    } else if let Some(decision) = req.activate.as_ref() {
        if !decision.confirmed || decision.review.len() != 64 || decision.slot_ref.len() != 64 {
            return Err(invalid());
        }
        service.commit_admitted(COMMAND, epoch, |store| {
            activate(service, store, epoch, &req, decision)
        })?
    } else {
        let store = service.store_guard()?;
        inventory(service, &store, epoch, &req, now_ms())?.response
    };
    let _authority = service.authority_guard(COMMAND, epoch)?;
    Ok(result)
}

fn activate(
    service: &OrchestrationService,
    store: &OrchestrationStore,
    epoch: u64,
    req: &Request,
    decision: &Activation,
) -> Result<Value> {
    let now = now_ms();
    let snapshot = inventory(service, store, epoch, req, now)?;
    if snapshot.response["review"] != decision.review {
        return Err(OrchestrationError::new(
            ErrorCode::PreviewStale,
            false,
            "orch.error.previewStale",
        ));
    }
    if !snapshot.response["rotation"].is_null() {
        return Err(invalid());
    }
    let (_, entry) = snapshot
        .choices
        .into_iter()
        .find(|(id, _)| id == &decision.slot_ref)
        .ok_or_else(invalid)?;
    let selected = |response: &Value| {
        response["items"].as_array().is_some_and(|items| {
            items
                .iter()
                .any(|row| row["slotRef"] == decision.slot_ref && row["active"] == true)
        })
    };
    if selected(&snapshot.response) {
        return Err(invalid());
    }
    let selection = Selection {
        profile: req.generation.clone(),
        revision: uuid::Uuid::new_v4().to_string(),
        login: entry.login,
        suspended: false,
        rotation: None,
    };
    persist(store, &selection, now, true)?;
    let fresh = inventory(service, store, epoch, req, now_ms())?.response;
    if !selected(&fresh) {
        return Err(invalid());
    }
    event(store, &req.provider, "provider.account_selected", now)?;
    Ok(fresh)
}

fn persist(store: &OrchestrationStore, selection: &Selection, now: i64, pin: bool) -> Result<()> {
    if let Some(prior) = chosen(store, &selection.login.identity.provider)? {
        if super::model_gateway::reserved_slot(prior.login.slot.as_deref())
            && (selection.suspended || prior.login != selection.login)
        {
            super::model_gateway::limits::Scope::new(&prior.login)?.cancel(store)?;
        }
    }
    let login = &selection.login;
    let mut values = vec![(key(&login.identity.provider), json!(selection))];
    if pin {
        store.pin_login_witness(&login.identity, &login.witness, now)?;
        values.push((instance_key(&login.identity), json!(login.identity)));
    }
    for (key, value) in values {
        store.conn.execute(
            "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)
             ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at",
            params![key,value.to_string(),now]
        ).map_err(|e|store_err("select verified provider login",e))?;
    }
    Ok(())
}

fn event(store: &OrchestrationStore, provider: &str, kind: &str, now: i64) -> Result<u64> {
    store
        .append_event(None, provider, 1, kind, &json!({"provider":provider}), now)
        .map_err(|e| super::scheduler::store_msg_err(&e))
}
