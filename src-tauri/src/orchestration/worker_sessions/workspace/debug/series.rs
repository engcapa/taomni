//! The reviewer chooses one starting breakpoint and a fixed consecutive
//! series. No participant may add another step to an approved observation.
use super::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Consent {
    pub review: String,
    target_digest: String,
    sha256: String,
    line: u32,
    variable: String,
    public_source: bool,
    compile_and_run: bool,
    break_and_step: bool,
    inspect_locals: bool,
    evaluate_variable: bool,
    release_values: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Batch {
    step_count: u32,
    stop_lines: Vec<u32>,
    dispatch_id: String,
    run_id: String,
    agent_id: String,
    release_all_steps: bool,
}

pub(super) fn following(bytes: &[u8], first: &Sample, count: u32) -> Result<Vec<Sample>> {
    if !(2..=4).contains(&count) {
        return Err(denied());
    }
    let mut rest = Vec::new();
    for _ in 1..count {
        let prior = rest.last().unwrap_or(first);
        let step = Sample::parse(bytes, prior.next, &first.name)?;
        if step.count != first.count || step.prior != prior.after {
            return Err(denied());
        }
        rest.push(step);
    }
    Ok(rest)
}

impl Plan {
    pub(in crate::orchestration::worker_sessions) fn is_series(&self) -> bool {
        !self.following.is_empty()
    }

    pub(super) fn extend(&mut self, count: u32) -> Result<()> {
        if self.is_series() || self.authorized.get().is_some() {
            return Err(denied());
        }
        self.following = following(&self.file.bytes()?, &self.sample, count)?;
        self.digest = hex::encode(Sha256::digest(
            json!([
                "taomni.dap.c-steps.v1",
                self.digest,
                count,
                self.lines(),
                "debugSteps"
            ])
            .to_string(),
        ));
        Ok(())
    }

    fn lines(&self) -> Vec<u32> {
        std::iter::once(self.sample.line)
            .chain(
                std::iter::once(&self.sample)
                    .chain(&self.following)
                    .map(|s| s.next),
            )
            .collect()
    }

    pub(super) fn decorate(&self, value: &mut Value) {
        if self.is_series() {
            value["view"] = json!("debugSteps");
            value["stepCount"] = json!(self.following.len() + 1);
            value["stopLines"] = json!(self.lines());
        }
    }

    pub(super) fn matches(&self, values: &[i32]) -> bool {
        std::iter::once(self.sample.prior)
            .chain(
                std::iter::once(&self.sample)
                    .chain(&self.following)
                    .map(|s| s.after),
            )
            .eq(values.iter().copied())
    }

    pub(super) fn series_response(&self, answer: &Observation) -> Result<Value> {
        if !self.is_series() || !self.matches(&answer.values) {
            return Err(denied());
        }
        let stops = self
            .lines()
            .into_iter()
            .zip(&answer.values)
            .map(|(line, value)| json!({"line":line, "value":value}))
            .collect::<Vec<_>>();
        Ok(
            json!({"operationId":answer.id,"action":super::super::DEBUG,"view":"debugSteps",
            "variable":self.sample.name,"stepCount":self.following.len()+1,"stops":stops}),
        )
    }
}

pub(super) fn start(
    pending: Arc<Review>,
    owner: &Arc<OrchestrationService>,
    approval: Consent,
    batch: Option<Batch>,
    spawn: impl FnOnce(Arc<Operation>),
) -> Result<Value> {
    let plan = pending.debug_sample()?;
    if !approval.public_source
        || !approval.compile_and_run
        || !approval.break_and_step
        || !approval.inspect_locals
        || !approval.evaluate_variable
        || !approval.release_values
        || approval.target_digest != plan.digest
        || approval.sha256 != plan.file.sha
        || approval.line != plan.sample.line
        || approval.variable != plan.sample.name
        || plan.is_series() != batch.is_some()
    {
        return Err(denied());
    }
    if let Some(grant) = batch
        && (!grant.release_all_steps
            || grant.step_count as usize != plan.following.len() + 1
            || grant.stop_lines != plan.lines()
            || grant.dispatch_id != pending.access.dispatch
            || grant.agent_id != pending.access.agent
            || grant.run_id != pending.access.run)
    {
        return Err(denied());
    }
    plan.authorized.set(()).map_err(|_| denied())?;
    let op = Operation::new(pending)?;
    op.start(owner)?;
    let mut view = json!({"status":"started","operationId":op.id,"review":approval.review,
        "expiresAtMs":op.expires,"targetDigest":approval.target_digest});
    op.approval.debug_sample()?.decorate(&mut view);
    spawn(op);
    Ok(view)
}
