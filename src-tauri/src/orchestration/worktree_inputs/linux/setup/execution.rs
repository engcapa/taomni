//! Run before final plan approval, so the owner can inspect the exact
//! generated file. No attempt or worker can start the generator itself.
use super::*;
use std::sync::atomic::Ordering;
use tokio::process::{Child, Command};

#[derive(Clone)]
struct Run {
    id: String,
    job: Arc<Job>,
    owner: Arc<OrchestrationService>,
}

impl Run {
    fn take(owner: Arc<OrchestrationService>, req: &Request, epoch: u64) -> Result<Self> {
        let Action::RunSetup {
            review,
            manifest,
            index,
            sha256,
            offline: true,
            confirmed: true,
        } = &req.input
        else {
            return Err(denied());
        };
        let id = reference(review)?;
        let job = owner.worktree_inputs.1.job(&id)?;
        let r = &job.preview;
        r.current(&owner, now_ms())?;
        if r.subscription != req.subscription_id
            || r.epoch != epoch
            || r.plan.run != req.run_id
            || r.plan.task != req.task_id
            || r.plan.generation != req.generation
            || r.plan.revision.to_string() != req.revision
            || &r.manifest != manifest
            || r.index != *index
            || r.selected.sha256 != *sha256
            || r.generated.is_some()
            || job.stop.is_cancelled()
            || job.running.swap(true, Ordering::AcqRel)
        {
            return Err(changed());
        }
        Ok(Self { id, job, owner })
    }

    fn live(&self) -> bool {
        let r = &self.job.preview;
        !self.job.stop.is_cancelled()
            && r.current(&self.owner, now_ms()).is_ok()
            && self
                .owner
                .worktree_inputs
                .1
                .job(&self.id)
                .is_ok_and(|j| Arc::ptr_eq(&j, &self.job))
    }

    fn check(&self, s: &OrchestrationStore) -> Result<()> {
        let r = &self.job.preview;
        if !self.live()
            || r.plan != Plan::pending(s, &r.plan.run, &r.plan.task)?
            || !self.job.tool.current()
            || self.job.tool.binding() != r.selected.evidence
        {
            return Err(changed());
        }
        r.catalog.verify_dirs(&r.plan.root)
    }

    fn prepare(&self) -> Result<(Zeroizing<String>, String)> {
        let r = &self.job.preview;
        {
            let store = self.owner.store_guard()?;
            self.check(&store)?;
        }
        let profile = self.owner.data_dir().ok_or_else(denied)?;
        if Catalog::read(&r.plan, profile)? != r.catalog {
            return Err(changed());
        }
        let input = read_blob(&r.plan, recipe(r)?, r.epoch)?;
        if input.len() != r.selected.bytes
            || hex::encode(Sha256::digest(input.as_bytes())) != r.selected.sha256
        {
            return Err(changed());
        }
        let op = self.owner.commit_admitted(COMMAND, r.epoch, |s| {
            self.check(s)?;
            audit::begin(s, r, &self.id, now_ms())
        })?;
        Ok((input, op))
    }

    fn launch(&self, op: &str, cmd: &mut Command) -> Result<Child> {
        let s = self.owner.store_guard()?;
        self.check(&s)?;
        audit::pending(&s, op)?;
        let r = &self.job.preview;
        let _guard = self.owner.authority_guard(COMMAND, r.epoch)?;
        self.owner.with_owner_subscription(&r.subscription, || {
            r.authority(&self.owner, now_ms())?;
            if self.job.stop.is_cancelled() || !self.job.tool.current() {
                return Err(changed());
            }
            cmd.spawn().map_err(|_| unavailable())
        })
    }

    fn publish(&self, op: String, body: Zeroizing<String>) -> Result<Value> {
        let r = &self.job.preview;
        let draft = make_output(r, op.clone(), body)?;
        let review = Uuid::new_v4().to_string();
        let id = reference(&review)?;
        self.owner.commit_admitted(COMMAND, r.epoch, |s| {
            self.check(s)?;
            let receipt = audit::receipt(&op, recipe(r)?, &draft.selected)?;
            audit::finish(s, &op, Ok(&receipt))?;
            verified(s, &draft)?;
            Ok(())
        })?;
        let output = draft.generated.as_ref().ok_or_else(changed)?;
        let result = json!({"status":"review","index":draft.index,"catalog":catalog_value(&draft.plan,&draft.catalog,&draft.manifest),
            "review":review,"expiresAtMs":draft.started+TTL,"text":output.body.as_str(),
            "bytes":draft.selected.bytes,"sha256":draft.selected.sha256,"generated":output.proof});
        let s = self.owner.store_guard()?;
        self.check(&s)?;
        verified(&s, &draft)?;
        let _gate = self.owner.authority_guard(COMMAND, r.epoch)?;
        self.owner.with_owner_subscription(&r.subscription, || {
            r.authority(&self.owner, now_ms())?;
            if self.job.stop.is_cancelled() {
                return Err(changed());
            }
            retire_later(&self.owner, id.clone(), true)?;
            self.owner.worktree_inputs.publish(id, draft)?;
            Ok(result)
        })
    }

    fn failure(&self, op: &str, outcome: generator::Failure) -> Result<Value> {
        let r = &self.job.preview;
        self.owner
            .commit_admitted(COMMAND, r.epoch, |s| audit::finish(s, op, Err(outcome)))?;
        if !self.live() {
            return Err(changed());
        }
        let message = match outcome {
            generator::Failure::Unconfirmed => "unconfirmed",
            generator::Failure::Nonzero(_) => "failed",
            generator::Failure::Refused => "unavailable",
            _ => "rejected",
        };
        Ok(json!({"status":message}))
    }
}

pub(super) fn make_output(
    r: &Review,
    operation: String,
    body: Zeroizing<String>,
) -> Result<Review> {
    if !source::public(&body, r.epoch) || !is_id(&operation, 64) || r.generated.is_some() {
        return Err(denied());
    }
    let mut item = r.clone();
    let proof = Proof {
        operation,
        exit: 0,
        environment: r.selected.evidence.clone(),
        script_sha256: r.selected.sha256.clone(),
    };
    item.started = now_ms();
    item.since = Instant::now();
    item.selected.bytes = body.len();
    item.selected.sha256 = hex::encode(Sha256::digest(body.as_bytes()));
    let receipt = audit::receipt(&proof.operation, recipe(r)?, &item.selected)?;
    let binding = hash(&(&proof, &receipt))?;
    item.selected.evidence = binding.clone();
    item.generated = Some(Arc::new(Output {
        body,
        proof,
        binding,
    }));
    Ok(item)
}

pub(in crate::orchestration::worktree_mgr::inputs::linux) async fn execute(
    owner: Arc<OrchestrationService>,
    request: Request,
    epoch: u64,
) -> Result<Value> {
    let run = Run::take(owner, &request, epoch)?;
    let _dismiss = scopeguard::guard(run.clone(), |run| {
        let _ = run.owner.worktree_inputs.1.dismiss(&run.id);
    });
    let checked = run.clone();
    let (input, op) = tokio::task::spawn_blocking(move || checked.prepare())
        .await
        .map_err(|_| changed())??;
    let active = run.clone();
    let output = run
        .job
        .tool
        .run(
            input,
            run.job.stop.clone(),
            move || active.live(),
            |cmd| run.launch(&op, cmd).ok(),
        )
        .await;
    let result = match output {
        Ok(body) if source::public(&body, epoch) => run.publish(op, body)?,
        Ok(_) => run.failure(&op, generator::Failure::Rejected)?,
        Err(error) => run.failure(&op, error)?,
    };
    Ok(
        json!({"generation":request.generation,"subscriptionId":request.subscription_id,
        "runId":request.run_id,"taskId":request.task_id,"revision":request.revision,"result":result}),
    )
}
