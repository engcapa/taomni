//! Two separate permissions. First run a pinned generator in a private
//! offline sandbox. Only a new review can release the bounded output.
use super::*;
use crate::orchestration::{
    worker_sessions::workspace::generator, worktrees::WorktreeSetupCommand,
};
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

mod audit;
mod execution;
pub(super) use execution::execute;

const SETUP: &str = "worktree.setup.linux.v1";

pub(super) fn script(step: &WorktreeSetupCommand) -> Option<String> {
    let name = generator::script(step)?;
    name.split('/')
        .all(|part| {
            crate::orchestration::picker_input::normal(part)
                && !crate::orchestration::search_projection::sensitive_name(part)
                && !["node_modules", "vendor", "target"]
                    .contains(&part.to_ascii_lowercase().as_str())
        })
        .then_some(name)
}

fn recipe(r: &Review) -> Result<&WorktreeSetupCommand> {
    r.catalog
        .generators
        .get(r.index)
        .filter(|command| {
            command
                .reviewed_output
                .as_ref()
                .is_some_and(|out| out.file == r.selected.file)
        })
        .ok_or_else(changed)
}

fn read_blob(plan: &Plan, step: &WorktreeSetupCommand, epoch: u64) -> Result<Zeroizing<String>> {
    let name = script(step).ok_or_else(denied)?;
    let git =
        |args: &[&str]| WorktreeManager::run_safe_git_raw(&plan.root, args).map_err(|_| changed());
    let row = git(&["ls-tree", "-z", "--full-tree", &plan.commit, "--", &name])?;
    let (prefix, leaf) = row.split_once('\t').ok_or_else(denied)?;
    let id = prefix
        .strip_prefix("100644 blob ")
        .filter(|v| is_id(v, 40))
        .ok_or_else(denied)?;
    if leaf != format!("{name}\0") {
        return Err(denied());
    }
    let size = git(&["cat-file", "-s", id])?
        .trim_end()
        .parse::<usize>()
        .map_err(|_| denied())?;
    if !(1..=source::LIMIT).contains(&size) {
        return Err(denied());
    }
    let body = Zeroizing::new(git(&["cat-file", "blob", id])?);
    if size != body.len() || !source::public(&body, epoch) {
        return Err(denied());
    }
    Ok(body)
}

fn catalog_value(plan: &Plan, catalog: &Catalog, manifest: &str) -> Value {
    let names = catalog
        .generators
        .iter()
        .filter_map(|cmd| cmd.reviewed_output.as_ref().map(|v| v.file.as_str()))
        .collect::<Vec<_>>();
    json!({"projectId":plan.root,"baseRef":plan.base,"agentId":plan.agent,"commit":plan.commit,
        "files":names,"limitBytes":source::LIMIT,"manifest":manifest})
}

struct Job {
    preview: Review,
    tool: generator::Generator,
    stop: CancellationToken,
    running: std::sync::atomic::AtomicBool,
}

#[derive(Default)]
pub(super) struct Pending(Mutex<BTreeMap<String, Arc<Job>>>);

impl Pending {
    fn job(&self, id: &str) -> Result<Arc<Job>> {
        self.0
            .lock()
            .map_err(|_| denied())?
            .get(id)
            .cloned()
            .ok_or_else(changed)
    }
    pub(super) fn get(&self, id: &str) -> Result<Review> {
        Ok(self.job(id)?.preview.clone())
    }
    pub(super) fn dismiss(&self, id: &str) -> Result<()> {
        let job = self
            .0
            .lock()
            .map_err(|_| denied())?
            .remove(id)
            .ok_or_else(changed)?;
        job.stop.cancel();
        Ok(())
    }
    pub(super) fn revoke(&self) {
        let jobs = std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()));
        for (_, job) in jobs {
            job.stop.cancel();
        }
    }
    fn publish(&self, id: String, item: Job) -> Result<()> {
        let mut jobs = self.0.lock().map_err(|_| denied())?;
        jobs.retain(|_, job| {
            if job.preview.since.elapsed().as_millis() >= TTL as u128 {
                job.stop.cancel();
                false
            } else {
                true
            }
        });
        if jobs.len() >= 8
            || jobs.contains_key(&id)
            || jobs
                .values()
                .any(|x| x.preview.plan.task == item.preview.plan.task)
        {
            return Err(changed());
        }
        jobs.insert(id, Arc::new(item));
        Ok(())
    }
}

fn retire_later(owner: &Arc<OrchestrationService>, id: String, output: bool) -> Result<()> {
    let weak = Arc::downgrade(owner);
    tokio::runtime::Handle::try_current()
        .map_err(|_| denied())?
        .spawn(async move {
            tokio::time::sleep(Duration::from_millis(TTL as u64)).await;
            if let Some(owner) = weak.upgrade() {
                if output {
                    let _ = owner.worktree_inputs.remove(&id);
                } else {
                    let _ = owner.worktree_inputs.1.dismiss(&id);
                }
            }
        });
    Ok(())
}

pub(super) fn inspect(
    request: &Request,
    owner: &Arc<OrchestrationService>,
    plan: Plan,
    catalog: Catalog,
    epoch: u64,
) -> Result<Value> {
    let manifest = hash(&(
        SETUP,
        &plan,
        &catalog,
        owner.instance_id(),
        &request.subscription_id,
        epoch,
    ))?;
    let list = catalog_value(&plan, &catalog, &manifest);
    if matches!(request.input, Action::ListSetup {}) {
        let s = owner.store_guard()?;
        if Plan::pending(&s, &plan.run, &plan.task)? != plan {
            return Err(changed());
        }
        let _gate = owner.authority_guard(COMMAND, epoch)?;
        return owner.with_owner_subscription(&request.subscription_id, || {
            Ok(json!({"status":"setupList","catalog":list}))
        });
    }
    let Action::ReadSetup {
        manifest: choice,
        index,
        confirmed: true,
    } = &request.input
    else {
        return Err(denied());
    };
    if &manifest != choice || request.plan(owner, epoch)? != plan {
        return Err(changed());
    }
    let step = catalog.generators.get(*index).ok_or_else(changed)?;
    let output = step.reviewed_output.as_ref().ok_or_else(denied)?;
    let tool = generator::Generator::resolve(step).map_err(|_| unavailable())?;
    source::ignored(&plan.root, &output.file, false)?;
    let body = read_blob(&plan, step, epoch)?;
    let review = Uuid::new_v4().to_string();
    let id = reference(&review)?;
    let started = now_ms();
    let selected = Stamp {
        file: output.file.clone(),
        evidence: tool.binding(),
        sha256: hex::encode(Sha256::digest(body.as_bytes())),
        bytes: body.len(),
    };
    let reply = json!({"catalog":list,"index":index,"status":"script","review":review,
        "text":body.as_str(),"sha256":selected.sha256,"bytes":selected.bytes,"expiresAtMs":started+TTL,
        "step":step,"environment":selected.evidence});
    let item = Review {
        plan,
        catalog,
        manifest,
        index: *index,
        selected,
        generated: None,
        started,
        since: Instant::now(),
        instance: owner.instance_id().into(),
        owner: Arc::downgrade(owner),
        epoch,
        subscription: request.subscription_id.clone(),
    };
    item.catalog.verify_dirs(&item.plan.root)?;
    let s = owner.store_guard()?;
    if item.plan != Plan::pending(&s, &item.plan.run, &item.plan.task)? {
        return Err(changed());
    }
    item.current(owner, now_ms())?;
    let _gate = owner.authority_guard(COMMAND, epoch)?;
    owner.with_owner_subscription(&request.subscription_id, || {
        retire_later(owner, id.clone(), false)?;
        owner.worktree_inputs.1.publish(
            id,
            Job {
                preview: item,
                tool,
                stop: CancellationToken::new(),
                running: Default::default(),
            },
        )?;
        Ok(reply)
    })
}

fn unavailable() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::RuntimeUnavailable,
        false,
        "orch.error.worktreeSetupUnavailable",
    )
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Proof {
    operation: String,
    script_sha256: String,
    environment: String,
    exit: u8,
}

pub(super) struct Output {
    proof: Proof,
    binding: String,
    body: Zeroizing<String>,
}

impl Output {
    pub(super) fn bytes(&self, r: &Review) -> Result<Zeroizing<String>> {
        if self.proof.exit != 0
            || r.selected.evidence != self.binding
            || self.body.len() != r.selected.bytes
            || !source::public(&self.body, r.epoch)
            || hex::encode(Sha256::digest(self.body.as_bytes())) != r.selected.sha256
            || !is_id(&self.proof.script_sha256, 64)
            || !is_id(&self.proof.environment, 64)
            || !is_id(&self.proof.operation, 64)
        {
            return Err(changed());
        }
        Ok(self.body.clone())
    }
}

pub(super) fn check_declaration(r: &Review, cfg: &WorktreeConfig) -> Result<()> {
    let original = recipe(r)?;
    let output = r.generated.as_ref().ok_or_else(changed)?;
    if cfg.setup.iter().filter(|c| *c == original).count() != 1
        || generator::Generator::resolve(original)
            .map_err(|_| unavailable())?
            .binding()
            != output.proof.environment
    {
        return Err(changed());
    }
    Ok(())
}

pub(super) fn verified(s: &OrchestrationStore, r: &Review) -> Result<Option<String>> {
    let Some(item) = r.generated.as_ref() else {
        return Ok(None);
    };
    let cmd = recipe(r)?;
    let digest = audit::receipt(&item.proof.operation, cmd, &r.selected)?;
    if r.selected.evidence != item.binding || item.binding != hash(&(&item.proof, &digest))? {
        return Err(changed());
    }
    audit::paired(s, &item.proof.operation, &digest)?;
    Ok(Some(item.proof.operation.clone()))
}

pub(super) fn approved(
    s: &OrchestrationStore,
    r: &Review,
    p: Option<&Proof>,
) -> Result<Option<String>> {
    if r.generated.as_ref().map(|o| &o.proof) != p {
        return Err(denied());
    }
    verified(s, r)
}

pub(super) fn reclaim(
    s: &OrchestrationStore,
    op: &str,
    cfg: &WorktreeConfig,
    target: &Stamp,
) -> Result<bool> {
    let mut list = cfg.setup.iter().filter(|cmd| {
        cmd.reviewed_output
            .as_ref()
            .is_some_and(|out| out.file == target.file)
    });
    let Some(cmd) = list.next() else {
        return Ok(false);
    };
    if !is_id(op, 64) || list.next().is_some() || script(cmd).is_none() {
        return Ok(false);
    }
    audit::paired(s, op, &audit::receipt(op, cmd, target)?)?;
    Ok(true)
}

#[cfg(test)]
mod tests;
