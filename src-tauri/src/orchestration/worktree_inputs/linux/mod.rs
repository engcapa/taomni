//! One explicitly reviewed file for the first read-only analysis attempt.
//! No input data in the approval ledger, run spec, logs or worker prompt.
use super::*;
use crate::orchestration::{
    command_authority::verify_live_mutation,
    domain_auth,
    scheduler::ClaimedDispatch,
    service::OrchestrationService,
    store::now_ms,
    worktree_mgr::{ProvisionedWorktree, WorktreeManager},
};
use crate::viewer::paths::ScopedRoot;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex, Weak},
    time::Instant,
};
use uuid::Uuid;

mod delivery;
mod plan;
mod setup;
mod source;
pub(super) use delivery::copied;
pub(in crate::orchestration) use delivery::prepare;
use plan::Plan;
use source::{Catalog, Stamp};

const COMMAND: &str = "orchestration_workspace_job";
const TTL: i64 = 120_000;
const POLICY: &str = "worktree.input.v1";

fn is_id(id: &str, len: usize) -> bool {
    id.len() == len
        && !id.bytes().all(|b| b == b'0')
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn hash(data: &impl Serialize) -> Result<String> {
    Ok(hex::encode(Sha256::digest(
        serde_json::to_vec(data).map_err(|_| changed())?,
    )))
}

fn key(task: &str) -> String {
    format!("{POLICY}.approved.{task}")
}

fn reference(id: &str) -> Result<String> {
    if Uuid::parse_str(id).is_ok_and(|v| v.get_version_num() == 4 && v.to_string() == id) {
        hash(&(POLICY, id))
    } else {
        Err(denied())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    generation: String,
    subscription_id: String,
    task_id: String,
    run_id: String,
    revision: String,
    input: Action,
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Action {
    List {},
    ListSetup {},
    ReadSetup {
        manifest: String,
        index: usize,
        confirmed: bool,
    },
    RunSetup {
        review: String,
        manifest: String,
        index: usize,
        sha256: String,
        offline: bool,
        confirmed: bool,
    },
    Read {
        manifest: String,
        index: usize,
        confirmed: bool,
    },
    Dismiss {
        review: String,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Decision {
    review: String,
    task_id: String,
    manifest: String,
    index: usize,
    sha256: String,
    confirmed: bool,
    public: bool,
    #[serde(default)]
    generated: Option<setup::Proof>,
}

#[derive(Clone)]
struct Review {
    owner: Weak<OrchestrationService>,
    instance: String,
    subscription: String,
    epoch: u64,
    started: i64,
    since: Instant,
    plan: Plan,
    catalog: Catalog,
    manifest: String,
    selected: Stamp,
    generated: Option<Arc<setup::Output>>,
    index: usize,
}

impl Review {
    fn current(&self, owner: &OrchestrationService, now: i64) -> Result<()> {
        self.authority(owner, now)?;
        owner.with_owner_subscription(&self.subscription, || Ok(()))
    }
    // Approval unlocks the plan and refreshes the window subscription.
    // Preserve the owner instance and Vault epoch across that refresh.
    fn authority(&self, owner: &OrchestrationService, now: i64) -> Result<()> {
        if !std::ptr::eq(self.owner.as_ptr(), owner)
            || self.instance != owner.instance_id()
            || self.plan.generation != owner.generation()
            || !(self.started..self.started.saturating_add(TTL)).contains(&now)
            || self.since.elapsed().as_millis() >= TTL as u128
        {
            return Err(changed());
        }
        if !owner.is_primary_writer() || owner.is_read_only() {
            return Err(denied());
        }
        verify_live_mutation(owner, COMMAND, self.epoch)
    }
    fn binding(&self, id: &str) -> Result<String> {
        hash(&(
            POLICY,
            id,
            &self.instance,
            &self.subscription,
            self.epoch,
            self.started,
            &self.plan,
            &self.manifest,
            self.index,
            &self.selected,
        ))
    }
    fn bytes(&self) -> Result<zeroize::Zeroizing<String>> {
        self.catalog.verify_dirs(&self.plan.root)?;
        if let Some(output) = &self.generated {
            return output.bytes(self);
        }
        let (stamp, bytes) = source::read(&self.plan.root, &self.selected.file, self.epoch)?;
        if stamp != self.selected {
            return Err(changed());
        }
        Ok(bytes)
    }

    fn verify_source(&self) -> Result<()> {
        self.bytes().map(drop)
    }
}

#[derive(Default)]
pub(in crate::orchestration) struct Reviews(Mutex<BTreeMap<String, Review>>, setup::Pending);

impl Reviews {
    pub(in crate::orchestration) fn revoke(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.1.revoke();
    }
    fn get(&self, id: &str) -> Result<Review> {
        self.0
            .lock()
            .map_err(|_| denied())?
            .get(id)
            .cloned()
            .ok_or_else(changed)
    }
    fn publish(&self, id: String, item: Review) -> Result<()> {
        let mut slots = self.0.lock().map_err(|_| denied())?;
        slots.retain(|_, v| v.since.elapsed().as_millis() < TTL as u128);
        if slots.len() >= 16 || slots.contains_key(&id) {
            return Err(changed());
        }
        slots.insert(id, item);
        Ok(())
    }
    fn remove(&self, id: &str) -> Result<()> {
        self.0
            .lock()
            .map_err(|_| denied())?
            .remove(id)
            .ok_or_else(changed)?;
        Ok(())
    }
}

fn live(owner: &OrchestrationService, sub: &str, epoch: u64) -> Result<()> {
    if owner.is_read_only() || !owner.is_primary_writer() {
        return Err(denied());
    }
    verify_live_mutation(owner, COMMAND, epoch)?;
    owner.with_owner_subscription(sub, || Ok(()))
}

pub(crate) async fn execute(
    owner: Arc<OrchestrationService>,
    window: &str,
    request: Request,
) -> Result<Value> {
    if window != "main" || owner.generation() != request.generation {
        return Err(denied());
    }
    let epoch = owner.capture_request_epoch(COMMAND)?;
    live(&owner, &request.subscription_id, epoch)?;
    if matches!(request.input, Action::RunSetup { .. }) {
        return setup::execute(owner, request, epoch).await;
    }
    tokio::task::spawn_blocking(move || request.run(&owner, epoch))
        .await
        .map_err(|_| changed())?
}

impl Request {
    fn plan(&self, owner: &OrchestrationService, epoch: u64) -> Result<Plan> {
        live(owner, &self.subscription_id, epoch)?;
        let s = owner.store_guard()?;
        let plan = Plan::pending(&s, &self.run_id, &self.task_id)?;
        if plan.generation != self.generation || plan.revision.to_string() != self.revision {
            return Err(changed());
        }
        Ok(plan)
    }
    fn run(&self, owner: &Arc<OrchestrationService>, epoch: u64) -> Result<Value> {
        let base = |result: Value| {
            json!({"generation":self.generation,"subscriptionId":self.subscription_id,
            "runId":self.run_id,"taskId":self.task_id,"revision":self.revision,"result":result})
        };
        if let Action::Dismiss { review } = &self.input {
            let id = reference(review)?;
            let entry = owner
                .worktree_inputs
                .get(&id)
                .or_else(|_| owner.worktree_inputs.1.get(&id))?;
            if entry.subscription != self.subscription_id
                || entry.epoch != epoch
                || entry.plan.task != self.task_id
                || entry.plan.run != self.run_id
                || entry.plan.revision.to_string() != self.revision
                || entry.plan.generation != self.generation
            {
                return Err(denied());
            }
            // Even if acceptance raced dismissal, withdrawal can prevent a
            // future release. It cannot undo an already published copy.
            let s = owner.store_guard()?;
            let _gate = owner.authority_guard(COMMAND, epoch)?;
            owner.with_owner_subscription(&self.subscription_id, || {
                owner
                    .worktree_inputs
                    .remove(&id)
                    .or_else(|_| owner.worktree_inputs.1.dismiss(&id))
            })?;
            drop(s);
            return Ok(base(json!({"status":"dismissed","review":review})));
        }
        let plan = self.plan(owner, epoch)?;
        let profile = owner.data_dir().ok_or_else(denied)?;
        let catalog = Catalog::read(&plan, profile)?;
        if matches!(self.input, Action::ListSetup {} | Action::ReadSetup { .. }) {
            return setup::inspect(self, owner, plan, catalog, epoch).map(base);
        }
        let manifest = hash(&(
            POLICY,
            &plan,
            &catalog,
            owner.instance_id(),
            &self.subscription_id,
            epoch,
        ))?;
        let list = json!({"projectId":plan.root,"baseRef":plan.base,"commit":plan.commit,"agentId":plan.agent,
            "manifest":manifest,"files":catalog.names,"limitBytes":source::LIMIT});
        let Action::Read {
            manifest: requested,
            index,
            confirmed: true,
        } = &self.input
        else {
            if !matches!(self.input, Action::List {}) || self.plan(owner, epoch)? != plan {
                return Err(changed());
            }
            let _gate = owner.authority_guard(COMMAND, epoch)?;
            return owner.with_owner_subscription(&self.subscription_id, || {
                Ok(base(json!({"status":"list","catalog":list})))
            });
        };
        if requested != &manifest {
            return Err(changed());
        }
        let name = catalog.names.get(*index).ok_or_else(denied)?;
        source::ignored(&plan.root, name, true)?;
        if self.plan(owner, epoch)? != plan {
            return Err(changed());
        }
        let (selected, body) = source::read(&plan.root, name, epoch)?;
        let review = Uuid::new_v4().to_string();
        let id = reference(&review)?;
        let item = Review {
            instance: owner.instance_id().into(),
            subscription: self.subscription_id.clone(),
            epoch,
            owner: Arc::downgrade(owner),
            plan,
            catalog,
            manifest,
            selected,
            generated: None,
            index: *index,
            started: now_ms(),
            since: Instant::now(),
        };
        item.verify_source()?;
        let reply = base(
            json!({"status":"review","catalog":list,"index":index,"review":review,
            "expiresAtMs":item.started+TTL,"sha256":item.selected.sha256,"bytes":item.selected.bytes,"text":body.as_str()}),
        );
        let store = owner.store_guard()?;
        item.current(owner, now_ms())?;
        if item.plan != Plan::pending(&store, &self.run_id, &self.task_id)? {
            return Err(changed());
        }
        let _gate = owner.authority_guard(COMMAND, epoch)?;
        owner.with_owner_subscription(&self.subscription_id, || {
            owner.worktree_inputs.publish(id, item)?;
            Ok(reply)
        })
    }
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Approval {
    id: String,
    binding: String,
    at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    generated: Option<String>,
}

pub(super) fn approve(
    s: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    params: &Value,
    value: &Value,
    host: &DispatchHostContext,
    now: i64,
) -> Result<Value> {
    if host.vault_locked {
        return Err(denied());
    }
    let writer = Writer {
        entries: &host.worktree_inputs,
        epoch: host.vault_epoch,
        instance: &host.instance_id,
    };
    decide(s, principal, params, value, writer, now)
}

struct Writer<'a> {
    entries: &'a Reviews,
    epoch: u64,
    instance: &'a str,
}

fn decide(
    s: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    params: &Value,
    value: &Value,
    writer: Writer<'_>,
    now: i64,
) -> Result<Value> {
    let answer: Decision = serde_json::from_value(value.clone()).map_err(|_| denied())?;
    if answer.generated.is_some() != value.get("generated").is_some()
        || !answer.public
        || !answer.confirmed
        || s.conn.is_autocommit()
        || !domain_auth::is_desktop_human(principal)
        || principal.channel != "desktop:main"
        || principal.subject != "desktop-human"
        || principal.audience != "taomni.orchestration.desktop"
        || principal.device_id.as_deref() != Some("local-desktop")
        || principal.run_id.is_some()
        || principal.epoch.is_some()
        || params["decision"] != "approve"
        || params["approvedScope"] != json!(["worktree:read"])
        || params.as_object().is_none_or(|p| {
            p.keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "worktreeInput"
                        | "runId"
                        | "expectedProjectId"
                        | "expectedBaseRef"
                        | "decision"
                        | "approvedScope"
                )
            })
        })
    {
        return Err(denied());
    }
    let id = reference(&answer.review)?;
    let r = writer.entries.get(&id)?;
    let owner = r.owner.upgrade().ok_or_else(changed)?;
    r.current(&owner, now)?;
    if r.epoch != writer.epoch
        || r.instance != writer.instance
        || params["runId"] != r.plan.run
        || r.plan.task != answer.task_id
        || params["expectedBaseRef"] != r.plan.base
        || params["expectedProjectId"].as_str() != r.plan.root.to_str()
        || r.manifest != answer.manifest
        || r.selected.sha256 != answer.sha256
        || r.index != answer.index
        || r.plan != Plan::pending(s, &r.plan.run, &r.plan.task)?
    {
        return Err(changed());
    }
    let generated = setup::approved(s, &r, answer.generated.as_ref())?;
    r.verify_source()?;
    let record = Approval {
        generated,
        binding: r.binding(&id)?,
        id,
        at: now,
    };
    let raw = json!(record).to_string();
    s.conn
        .execute(
            "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)",
            params![key(&r.plan.task), raw, now],
        )
        .map_err(|_| changed())?;
    s.conn
        .execute(
            "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
        VALUES(?1,'desktop:main',?2,'approved',?3,?4)",
            params![
                hash(&(POLICY, s.generation(), &r.plan.task, "approved"))?,
                POLICY,
                raw,
                now
            ],
        )
        .map_err(|_| changed())?;
    if delivery::approval(s, &r.plan.task)?.as_ref() != Some(&record) {
        return Err(changed());
    }
    r.current(&owner, now_ms())?;
    let mut response = json!({"status":"approved","taskId":r.plan.task,"manifest":r.manifest,
        "sha256":r.selected.sha256,"index":r.index,"copied":false});
    if let Some(proof) = answer.generated {
        response["generated"] = json!(proof);
    }
    Ok(response)
}

#[cfg(test)]
mod tests;
