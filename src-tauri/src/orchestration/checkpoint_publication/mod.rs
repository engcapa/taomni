//! Capture into a private index, prepare a durable intent, and publish only
//! after rechecking the repository, dependencies and current Vault scope.
use super::{
    checkpoint_git::{checked_path, prepare_tree},
    checkpoints::{CapturedCheckpoint, DEFAULT_CHECKPOINT_QUOTA},
    contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest},
    domain_auth::is_desktop_human,
    service::OrchestrationService,
    store::{OrchestrationStore, now_ms},
    worktree_mgr::WorktreeManager,
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub(crate) mod artifacts;
mod inventory;
mod journal;
mod refs;
use inventory::Prior;
use refs::{Inventory, Repo};
pub(super) use refs::{name, publish_artifact, verify_tree};

#[cfg(test)]
pub(super) mod hosted;
#[cfg(test)]
mod tests;

type Result<T> = std::result::Result<T, OrchestrationError>;
const MAX_RETIRE: usize = 16;
const REPO_QUOTA: usize = 500;
const PENDING: &str = "checkpoint.review.v1";
const COMMAND: &str = "checkpoint.capture";
const TTL: i64 = 60_000;

pub(super) fn invalid() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::InvalidInput,
        false,
        "orch.error.checkpointInvalid",
    )
}
pub(super) fn changed() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::PreviewStale,
        false,
        "orch.error.checkpointChanged",
    )
}
fn full() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::Conflict, false, "orch.error.checkpointProtected")
}
fn unknown() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::EffectUnknown,
        false,
        "orch.error.checkpointUnconfirmed",
    )
}

fn digest<T: Serialize>(v: &T) -> Result<String> {
    Ok(hex::encode(Sha256::digest(
        serde_json::to_vec(v).map_err(|_| invalid())?,
    )))
}

fn read(s: &OrchestrationStore, key: &str) -> Result<Option<Value>> {
    let raw = s
        .conn
        .query_row("SELECT value_json FROM settings WHERE key=?1", [key], |r| {
            r.get::<_, String>(0)
        })
        .optional()
        .map_err(|_| changed())?;
    raw.map(|v| serde_json::from_str(&v).map_err(|_| changed()))
        .transpose()
}

fn write(s: &OrchestrationStore, key: &str, value: &Value, now: i64) -> Result<()> {
    s.conn.execute(
        "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)
         ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at",
        params![key,value.to_string(),now]
    ).map_err(|_|changed())?;
    Ok(())
}

fn authorize(actor: &AuthenticatedPrincipal) -> Result<()> {
    if !is_desktop_human(actor)
        || actor.channel != "desktop:main"
        || actor.subject != "desktop-human"
        || actor.audience != "taomni.orchestration.desktop"
    {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.scopeDenied",
        ));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Input {
    repo_root: PathBuf,
    thread_id: String,
    turn_id: String,
    quota: Option<usize>,
    quota_review: Option<String>,
    confirmed: Option<bool>,
}

impl Input {
    fn parse(raw: &Value) -> Result<Self> {
        let input: Self = serde_json::from_value(raw.clone()).map_err(|_| invalid())?;
        name(&input.thread_id, &input.turn_id)?;
        if !input.repo_root.is_absolute()
            || input.quota.is_some_and(|v| !(1..=REPO_QUOTA).contains(&v))
            || !matches!(
                (&input.quota_review, input.confirmed),
                (None, None) | (Some(_), Some(_))
            )
            || input
                .quota_review
                .as_deref()
                .is_some_and(|v| Uuid::parse_str(v).is_err())
        {
            return Err(invalid());
        }
        Ok(input)
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    repo: Repo,
    cp: CapturedCheckpoint,
    quota: usize,
    retire: Vec<Prior>,
    before: String,
    after: String,
}

impl Plan {
    fn build(s: &OrchestrationStore, repo: Repo, input: &Input) -> Result<Self> {
        let quota = input.quota.unwrap_or(DEFAULT_CHECKPOINT_QUOTA);
        let mut cp = prepare_tree(&repo.root, &input.thread_id, &input.turn_id)?;
        if !refs::oid(&cp.tree_oid) {
            return Err(invalid());
        }
        let mut inventory = repo.inventory()?;
        let retire = inventory::select(s, &repo, &inventory, &cp, quota)?;
        let before = digest(&inventory)?;
        for row in &retire {
            inventory.remove(&row.reference);
            cp.pruned_refs.push(row.reference.clone());
        }
        inventory.insert(cp.ref_name.clone(), cp.tree_oid.clone());
        Ok(Self {
            repo,
            cp,
            quota,
            retire,
            before,
            after: digest(&inventory)?,
        })
    }

    fn check(&self, s: &OrchestrationStore) -> Result<()> {
        self.repo.check()?;
        let inventory = self.repo.inventory()?;
        if self.before != digest(&inventory)?
            || inventory::select(s, &self.repo, &inventory, &self.cp, self.quota)? != self.retire
        {
            return Err(changed());
        }
        // Rebuild the isolated temporary index. Commit status cannot stand
        // in for worktree bytes, and a path can be added during the preview.
        let mut current = prepare_tree(&self.repo.root, &self.cp.thread_id, &self.cp.turn_id)?;
        current.pruned_refs = self.cp.pruned_refs.clone();
        if digest(&current)? != digest(&self.cp)? {
            return Err(changed());
        }
        Ok(())
    }

    fn projection(&self, review: &str, expires: i64) -> Value {
        let candidates: Vec<_> = self
            .retire
            .iter()
            .map(|item| {
                json!({
                    "refName":item.reference,"treeOid":item.tree,"createdAtMs":item.created
                })
            })
            .collect();
        json!({"status":"quotaReview","review":review,"expiresAtMs":expires,
            "threadId":self.cp.thread_id,"turnId":self.cp.turn_id,
            "treeOid":self.cp.tree_oid,"refName":self.cp.ref_name,
            "quota":self.quota,"repoQuota":REPO_QUOTA,"candidates":candidates})
    }
}

pub(super) fn prepare(
    s: &mut OrchestrationStore,
    actor: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    now: i64,
    epoch: u64,
) -> Result<(u64, Value, Option<&'static str>, String)> {
    authorize(actor)?;
    let input = Input::parse(&req.params)?;
    let target = digest(&(
        s.generation(),
        epoch,
        &actor.subject,
        &input.repo_root,
        &input.thread_id,
        &input.turn_id,
        input.quota,
    ))?;
    if input.confirmed == Some(false) {
        let review = read(s, PENDING)?.ok_or_else(changed)?;
        let token = input.quota_review.ok_or_else(invalid)?;
        if review["id"] != token || review["target"] != target {
            return Err(changed());
        }
        s.conn
            .execute("DELETE FROM settings WHERE key=?1", [PENDING])
            .map_err(|_| changed())?;
        let reply = json!({"status":"dismissed","review":token,"threadId":input.thread_id,"turnId":input.turn_id});
        return Ok((
            s.watermark_seq().map_err(|_| changed())?,
            reply,
            None,
            input.thread_id,
        ));
    }
    let repo = Repo::open(&input.repo_root)?;
    journal::reconcile(s, &repo, now)?;
    let plan = Plan::build(s, repo, &input)?;
    let binding = digest(&(s.generation(), epoch, &actor.subject, &plan))?;
    let result = match input.quota_review {
        None if !plan.retire.is_empty() => {
            let token = Uuid::new_v4().to_string();
            let until = now.checked_add(TTL).ok_or_else(invalid)?;
            write(
                s,
                PENDING,
                &json!({"id":token,"binding":binding,"target":target,"created":now,"expires":until}),
                now,
            )?;
            plan.projection(&token, until)
        }
        token => {
            let expires = if let Some(token) = token {
                let review = read(s, PENDING)?.ok_or_else(changed)?;
                let expires = review["expires"].as_i64().ok_or_else(changed)?;
                if plan.retire.is_empty()
                    || review["id"] != token
                    || review["binding"] != binding
                    || review["target"] != target
                    || expires <= now
                    || review["created"].as_i64().is_none_or(|v| v > now)
                {
                    return Err(changed());
                }
                s.conn
                    .execute("DELETE FROM settings WHERE key=?1", [PENDING])
                    .map_err(|_| changed())?;
                expires
            } else {
                now.checked_add(TTL).ok_or_else(invalid)?
            };
            journal::reserve(s, plan, actor, req, now, epoch, expires)?
        }
    };
    Ok((
        s.watermark_seq().map_err(|_| changed())?,
        result,
        None,
        input.thread_id,
    ))
}

pub(super) fn finish(
    service: &OrchestrationService,
    actor: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    epoch: u64,
    value: Value,
    replay: bool,
) -> Result<(u64, Value)> {
    authorize(actor)?;
    let mut guard = None;
    let result = service.commit(|s| {
        let input = Input::parse(&req.params)?;
        if input.confirmed == Some(false) && value["status"] == "dismissed" {
            return Ok((s.watermark_seq().map_err(|_| changed())?, value));
        }
        let repo = Repo::open(&input.repo_root)?;
        if value["status"] == "quotaReview" {
            if replay {
                return Err(changed());
            }
            let view = read(s, PENDING)?.ok_or_else(changed)?;
            if view["id"] != value["review"]
                || view["expires"].as_i64().is_none_or(|v| v <= now_ms())
            {
                return Err(changed());
            }
            return Ok((s.watermark_seq().map_err(|_| changed())?, value));
        }
        if replay && value.get("checkpointIntent").is_none() {
            let cp: CapturedCheckpoint =
                serde_json::from_value(value.clone()).map_err(|_| changed())?;
            if cp.ref_name != name(&input.thread_id, &input.turn_id)? {
                return Err(changed());
            }
            inventory::replay(s, &repo, &cp)?;
            return Ok((s.watermark_seq().map_err(|_| changed())?, value));
        }
        let intent = journal::load(s, &repo)?.ok_or_else(changed)?;
        if value["checkpointIntent"] != intent.id
            || intent.request != req.request_id
            || intent.principal != format!("{}:{}", actor.channel, actor.subject)
            || intent.plan.repo != repo
        {
            return Err(changed());
        }
        if replay {
            return journal::observed(s, &intent);
        }
        if intent.epoch != epoch || intent.expires <= now_ms() {
            return Err(changed());
        }
        let plan = &intent.plan;
        plan.check(s)?;
        // From the final state check under the Git ref locks until the
        // SQLite receipt commits, no other writer may change the decision.
        refs::publish(
            &repo,
            &plan.cp.ref_name,
            &plan.cp.tree_oid,
            &plan.retire,
            || {
                if digest(&repo.inventory()?)? != plan.before || intent.expires <= now_ms() {
                    return Err(changed());
                }
                guard = Some(service.authority_guard(COMMAND, epoch)?);
                Ok(())
            },
        )?;
        journal::observed(s, &intent)
    });
    drop(guard);
    let _release = service.authority_guard(COMMAND, epoch)?;
    result
}

pub(super) fn standalone(
    root: &Path,
    thread: &str,
    turn: &str,
    quota: usize,
) -> Result<CapturedCheckpoint> {
    name(thread, turn)?;
    let repo = Repo::open(root)?;
    let refs = repo.inventory()?;
    if inventory::excess(&refs, thread, quota)? != 0 {
        return Err(full());
    }
    let cp = prepare_tree(&repo.root, thread, turn)?;
    if refs.contains_key(&cp.ref_name) {
        return Err(changed());
    }
    refs::publish(&repo, &cp.ref_name, &cp.tree_oid, &[], || {
        if repo.inventory()? != refs {
            return Err(changed());
        }
        Ok(())
    })?;
    verify_tree(&repo.root, &cp.ref_name, &cp.tree_oid)?;
    Ok(cp)
}
