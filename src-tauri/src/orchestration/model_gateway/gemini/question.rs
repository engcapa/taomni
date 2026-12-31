//! An owner can retract the previous pair while its follow-up is still
//! unapproved. Cancellation and a distinct, funded draft commit together.
//! Neither this command nor the replacement carries an egress approval.
use super::*;
use crate::orchestration::model_gateway::COMMAND;

#[path = "question_replacement.rs"]
mod replacement;
pub(super) struct Withdrawal {
    run: String,
    task: String,
    revision: i64,
    binding: String,
    operation: String,
    cancelled_at: i64,
}
pub(super) const POLICY: &str = "model.gemini.question-only.v1";

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct Decision {
    generation: String,
    subscription_id: String,
    run_id: String,
    task_id: String,
    revision: String,
    followup: Intent,
}

#[derive(Deserialize)]
#[serde(tag = "action", deny_unknown_fields, rename_all = "camelCase")]
enum Intent {
    Review {},
    Replace(Replacement),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Replacement {
    review: String,
    question: String,
    limit_nano: String,
    cancel_previous_plan: bool,
    discard_pair: bool,
    approve_new_limit: bool,
    create_new_plan: bool,
}

struct Pending {
    project: String,
    base: String,
    question: String,
    revision: i64,
}

impl Pending {
    // Check the complete shape before asking the existing plan-cancellation
    // path to operate. It must never cascade to another task or reservation.
    fn read(s: &OrchestrationStore, run: &str, task: &str) -> Result<Self> {
        s.conn.query_row(
            "SELECT r.project_id, r.base_ref, r.objective, t.revision
             FROM runs r JOIN tasks t ON r.id=t.run_id
             WHERE r.id=?1 AND t.id=?2 AND r.state='active'
               AND r.coordinator_principal='desktop-human' AND r.lead_agent='ACP · Gemini'
               AND t.agent_id=r.lead_agent AND t.role='worker' AND t.parent_task_id IS NULL
               AND t.state='ready' AND t.attempt_count=0 AND t.active_dispatch_id IS NULL
               AND t.failure_reason IS NULL AND t.depth=0 AND t.revision>0
               AND json_type(t.spec_json,'$.planOnly')='true'
               AND json_type(t.spec_json,'$.approvedBy') IS NULL
               AND json_type(t.spec_json,'$.approvedAtMs') IS NULL
               AND json_type(t.spec_json,'$.cancelledBy') IS NULL
               AND json_extract(t.spec_json,'$.projectId')=r.project_id
               AND json_extract(t.spec_json,'$.baseRef')=r.base_ref
               AND json_extract(t.spec_json,'$.pinnedBaseCommit') IS r.pinned_base_commit
               AND json_extract(t.spec_json,'$.objective')=r.objective
               AND json_extract(t.spec_json,'$.phase')='analyze'
               AND json_array_length(t.requested_scope_json)=2
               AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='model.request')
               AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
               AND NOT EXISTS(SELECT 1 FROM tasks x WHERE (x.run_id=?1 AND x.id!=?2) OR x.parent_task_id=?2)
               AND NOT EXISTS(SELECT 1 FROM task_deps WHERE task_id=?2 OR depends_on_task_id=?2)
               AND NOT EXISTS(SELECT 1 FROM dispatches WHERE task_id=?2)
               AND NOT EXISTS(SELECT 1 FROM budget_reservations WHERE dispatch_id=?2)
               AND NOT EXISTS(SELECT 1 FROM settings WHERE key='model.plan.v1.'||?2)
               AND NOT EXISTS(SELECT 1 FROM effects WHERE run_id=?1 OR task_id=?2)
               AND NOT EXISTS(SELECT 1 FROM approvals WHERE run_id=?1)
               AND NOT EXISTS(SELECT 1 FROM gates WHERE run_id=?1)",
               params![run,task],
               |r| Ok(Self{project:r.get(0)?,base:r.get(1)?,question:r.get(2)?,revision:r.get(3)?})
        ).map_err(|_|denied())
    }

    fn verify(&self, s: &OrchestrationStore, plan: &Context, epoch: u64) -> Result<()> {
        if plan.epoch != epoch
            || !plan.manifest.dialog()
            || self.question.trim() != self.question
            || !plain(&self.question, 4096)
            || !safe_fields(&json!({"text":self.question}))
            || digest(self.question.as_bytes()) != plan.question_hash
        {
            return Err(denied());
        }
        // A reset, changed turn estimate, composite scope or outstanding
        // balance cannot be ported to another run.
        unused_limit(s, &plan.run, &plan.limit)?;
        check_plan(s, &plan.task, true, now_ms())
    }
}

fn unused_limit(s: &OrchestrationStore, run: &str, limit: &str) -> Result<()> {
    let valid: bool = s
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM budget_reservations p
            WHERE p.scope_key='run:'||?1 AND p.state='policy' AND p.limit_nano=?2
              AND p.dispatch_id='__policy__' AND p.turn_id='__policy__'
              AND p.reset_at_ms IS NULL AND p.reserved_nano='0' AND p.settled_nano='0'
              AND p.warned_80=0)
            AND (SELECT count(*) FROM budget_reservations WHERE scope_key='run:'||?1)=1
            AND NOT EXISTS(SELECT 1 FROM budget_reservations
              WHERE instr(scope_key, 'run:'||?1)>0 AND scope_key!='run:'||?1)",
            params![run, limit],
            |r| r.get(0),
        )
        .map_err(|_| denied())?;
    valid.then_some(()).ok_or_else(denied)
}

impl Decision {
    pub(in crate::orchestration::model_gateway::review) fn execute(
        self,
        owner: &OrchestrationService,
        window: &str,
        epoch: u64,
    ) -> Result<Value> {
        if window != "main"
            || !owner.is_primary_writer()
            || owner.is_read_only()
            || owner.generation() != self.generation
            || self.subscription_id.is_empty()
            || self.run_id.len() > 128
            || self.task_id.len() > 128
            || self.revision.len() > 19
        {
            return Err(denied());
        }
        if epoch != owner.capture_request_epoch(COMMAND)? {
            return Err(denied());
        }
        owner.with_owner_subscription(&self.subscription_id, || Ok(()))?;
        let result = match &self.followup {
            Intent::Review {} => {
                let store = owner.store_guard()?;
                let pending = self.pending(&store)?;
                let detail = self.review(owner, epoch, &store, &pending)?;
                let _guard = owner.authority_guard(COMMAND, epoch)?;
                return owner.with_owner_subscription(&self.subscription_id, || Ok(detail));
            }
            Intent::Replace(decision) => {
                let (old, next, receipt) = owner.commit_admitted(COMMAND, epoch, |s| {
                    let pending = self.pending(s)?;
                    let current = self.review(owner, epoch, s, &pending)?;
                    let plan = context(s, &self.task_id, now_ms())?.ok_or_else(denied)?;
                    if !decision.cancel_previous_plan
                        || !decision.discard_pair
                        || !decision.create_new_plan
                        || !decision.approve_new_limit
                        || decision.question != pending.question
                        || decision.limit_nano != plan.limit
                        || current["status"] != "paired"
                        || current["review"] != decision.review
                    {
                        return Err(denied());
                    }
                    owner.with_owner_subscription(&self.subscription_id, || Ok(()))?;
                    let (next, receipt) = replacement::replace(s, owner, pending, &plan, decision)?;
                    owner.with_owner_subscription(&self.subscription_id, || {
                        Ok((plan, next, receipt))
                    })
                })?;
                // The old token remains valid on rollback. No mutable
                // decision is reused once the database commit succeeds.
                old.stop.cancel();
                next.keep_until_expiry();
                receipt
            }
        };
        let _guard = owner.authority_guard(COMMAND, epoch)?;
        owner.with_owner_subscription(&self.subscription_id, || Ok(self.envelope(result)))
    }

    fn envelope(&self, mut v: Value) -> Value {
        v["generation"] = json!(self.generation);
        v["subscriptionId"] = json!(self.subscription_id);
        v["taskId"] = json!(self.task_id);
        v["runId"] = json!(self.run_id);
        v["revision"] = json!(self.revision);
        v
    }

    fn pending(&self, s: &OrchestrationStore) -> Result<Pending> {
        let pending = Pending::read(s, &self.run_id, &self.task_id)?;
        if pending.revision.to_string() != self.revision {
            return Err(denied());
        }
        Ok(pending)
    }

    fn review(
        &self,
        owner: &OrchestrationService,
        epoch: u64,
        s: &OrchestrationStore,
        pending: &Pending,
    ) -> Result<Value> {
        let Some(plan) = context(s, &self.task_id, now_ms())? else {
            return Ok(self.envelope(json!({"status":"ordinary"})));
        };
        if plan.run != self.run_id {
            return Err(denied());
        }
        pending.verify(s, &plan, epoch)?;
        let mut view = self.envelope(json!({
            "provider":ACCOUNT,"model":plan.manifest.model,"accountAlias":plan.account,
            "question":pending.question,"limitNano":plan.limit,"expiresAtMs":plan.expires,
        }));
        match &plan.payload {
            Payload::Pair { previous, response } => {
                view["status"] = json!("paired");
                view["previousQuestionBytes"] = json!(previous.len());
                view["previousAnswerBytes"] = json!(response.len());
                let proof = digest(
                    json!([
                        POLICY,
                        "preview",
                        owner.instance_id(),
                        epoch,
                        plan.operation,
                        plan.binding,
                        plan.login,
                        pending.project,
                        pending.base,
                        view
                    ])
                    .to_string()
                    .as_bytes(),
                );
                view["review"] = json!(proof);
            }
            Payload::Question(proof) => {
                view["status"] = json!("questionOnly");
                view["previousRunId"] = json!(proof.run);
                view["previousTaskId"] = json!(proof.task);
            }
        }
        if plan.expires <= now_ms() || plan.stop.is_cancelled() {
            return Err(denied());
        }
        Ok(view)
    }
}

pub(super) fn draft(
    s: &mut OrchestrationStore,
    project: String,
    base: String,
    question: &str,
    price: &str,
    now: i64,
) -> Result<(String, String)> {
    let input = CreateRunParams {
        project_id: project,
        base_ref: base,
        objective: question.to_owned(),
        lead_agent: "ACP · Gemini".into(),
        policy_ref: None,
    };
    let (run, task, _) =
        s.create_scoped_plan("desktop-human", &input, &["model.request".to_owned()], now)?;
    s.narrow_plan_scope(&run, &["worktree:read".into(), "model.request".into()])?;
    let limit = price.parse::<u128>().map_err(|_| denied())?;
    let scope = format!("run:{run}");
    s.set_budget_policy(&scope, limit, None, now)?;
    run_budget::configure(
        s,
        &scope,
        limit,
        &json!({"turnMode":"strict","turnNano":price}),
    )?;

    Ok((run, task))
}

pub(super) fn record(
    s: &OrchestrationStore,
    task: &str,
    id: &str,
    binding: &str,
    expires: i64,
    policy: &str,
    now: i64,
) -> Result<()> {
    let entry = json!({"review":binding,"operation":id,"expires":expires});
    let audit = entry.to_string();
    if s.conn
        .execute(
            "UPDATE tasks SET spec_json=json_set(spec_json,'$.geminiContext',?2)
          WHERE id=?1 AND json_extract(spec_json,'$.planOnly')=1 AND active_dispatch_id IS NULL",
            params![task, binding],
        )
        .map_err(|_| denied())?
        != 1
    {
        return Err(denied());
    }
    s.conn
        .execute(
            "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)",
            params![key(task), audit, now],
        )
        .map_err(|_| denied())?;
    s.conn
        .execute(
            "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
        VALUES(?1,'desktop:main',?2,'confirmed',?3,?4)",
            params![id, policy, audit, now],
        )
        .map_err(|_| denied())?;

    Ok(())
}
