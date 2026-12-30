//! A follow-up is one fresh, unapproved plan. Its CLI sees the new
//! question. Only Core holds the reviewed previous pair and can add it
//! to the separately approved Google request. No answer goes to SQLite.
use super::super::{
    Manifest,
    contract::safe_fields,
    gemini::{canonical, plain},
};
use super::{
    Access, Bound, Deserialize, OrchestrationService, Projection, Result, denied, digest, json,
    now_ms,
};
use crate::orchestration::{
    billing_admission::Login, contract::CreateRunParams, provider_accounts, run_budget,
    store::OrchestrationStore,
};
use rusqlite::params;
use serde_json::Value;
use std::{sync::Arc, time::Duration};
use tokio_util::sync::CancellationToken;
use zeroize::{Zeroize, Zeroizing};

const POLICY: &str = "model.gemini.context.v1";
const ACCOUNT: &str = "google-gemini";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Next {
    review: String,
    question: String,
    limit_nano: String,
    share_pair: bool,
    approve_limit: bool,
    create_plan: bool,
}

pub(super) fn present<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Next>, D::Error> {
    Next::deserialize(d).map(Some)
}

pub(in crate::orchestration) struct Context {
    task: String,
    run: String,
    source_task: String,
    source_operation: String,
    operation: String,
    binding: String,
    question_hash: String,
    previous: Zeroizing<String>,
    response: Zeroizing<String>,
    limit: String,
    login: String,
    manifest: Manifest,
    epoch: u64,
    expires: i64,
    stop: CancellationToken,
    timer: tokio::runtime::Handle,
}

fn login_stamp(login: &Login) -> Result<String> {
    Ok(digest(&serde_json::to_vec(login).map_err(|_| denied())?))
}

fn selected(
    s: &OrchestrationStore,
    owner: &OrchestrationService,
    dispatch: &str,
) -> Result<String> {
    let path = owner.data_dir().ok_or_else(denied)?;
    let now = now_ms();
    let current = provider_accounts::login_for(s, path, ACCOUNT, None, now)?.ok_or_else(denied)?;
    let assigned =
        provider_accounts::login_for(s, path, ACCOUNT, Some(dispatch), now)?.ok_or_else(denied)?;
    if current != assigned || !super::super::reserved_slot(current.slot.as_deref()) {
        return Err(denied());
    }
    login_stamp(&assigned)
}

fn key(task: &str) -> String {
    format!("model.plan.v1.context.{task}")
}

impl Context {
    pub(super) fn keep_until_expiry(self: Arc<Self>) {
        let delay = Duration::from_millis(self.expires.saturating_sub(now_ms()).max(0) as u64);
        let timer = self.timer.clone();
        timer.spawn(async move {
            tokio::select! {
                _=self.stop.cancelled()=>{},
                _=tokio::time::sleep(delay)=>{},
            }
            self.stop.cancel();
        });
    }

    pub(super) fn valid(&self, s: &OrchestrationStore, now: i64) -> Result<()> {
        if self.expires <= now || self.stop.is_cancelled() {
            return Err(denied());
        }
        let next:String=s.conn.query_row(
            "SELECT r.objective FROM tasks t JOIN runs r ON t.run_id=r.id
             JOIN settings k ON k.key=?3 AND json_extract(k.value_json,'$.review')=?4
               AND k.value_json=?12
             JOIN audit_log a ON a.operation_id=?5 AND a.result=k.value_json AND a.created_at=k.updated_at
             JOIN budget_reservations p ON p.scope_key='run:'||r.id AND p.state='policy'
             WHERE t.id=?1 AND r.id=?2 AND r.coordinator_principal='desktop-human'
               AND r.lead_agent=t.agent_id AND t.agent_id='ACP · Gemini' AND t.parent_task_id IS NULL
               AND t.role='worker' AND t.requested_scope_json='[\"worktree:read\",\"model.request\"]'
               AND json_extract(t.spec_json,'$.geminiContext')=?4 AND json_extract(t.spec_json,'$.objective')=r.objective
               AND json_extract(t.spec_json,'$.turnMode')='strict' AND json_extract(t.spec_json,'$.estimatedTurnNano')=?6
               AND p.limit_nano=?6 AND p.dispatch_id='__policy__' AND p.turn_id='__policy__'
               AND a.policy=?7 AND a.decision='confirmed' AND a.actor='desktop:main'
               AND (SELECT count(*) FROM audit_log WHERE operation_id=?5)=1
               AND EXISTS (SELECT 1 FROM effects e JOIN gemini_response_usage m ON m.operation_id=e.operation_id
                 JOIN dispatches d ON d.id=e.dispatch_id AND d.task_id=e.task_id
                 JOIN tasks t0 ON t0.id=d.task_id JOIN runs r0 ON r0.id=t0.run_id
                 WHERE e.task_id=?8 AND e.operation_id=?9 AND e.state='confirmed' AND e.kind='model.request'
                   AND d.outcome='succeeded' AND d.state IN ('stopping','settled') AND d.epoch=1
                   AND m.dispatch_id=d.id AND m.profile_generation=?10 AND r0.project_id=r.project_id
                   AND r0.base_ref=r.base_ref AND r0.pinned_base_commit IS r.pinned_base_commit
                   AND r0.pinned_repo_root IS r.pinned_repo_root AND r0.objective=?11)
               AND NOT EXISTS(SELECT 1 FROM tasks other WHERE other.run_id=r.id AND other.id!=t.id)",
            params![self.task,self.run,key(&self.task),self.binding,self.operation,self.limit,POLICY,
                self.source_task,self.source_operation,s.generation(),self.previous.as_str(),
                json!({"review":self.binding,"operation":self.operation,"expires":self.expires}).to_string()],|r|r.get(0)
        ).map_err(|_|denied())?;
        if digest(next.as_bytes()) != self.question_hash
            || !s.approved_model_plan(&self.source_task)?
        {
            return Err(denied());
        }
        Ok(())
    }

    fn extend(&self, request: &mut Projection) -> Result<()> {
        let mut body: Value = serde_json::from_str(&request.body).map_err(|_| denied())?;
        let text = body["contents"][0]["parts"][0]["text"]
            .as_str()
            .ok_or_else(denied)?;
        if digest(text.as_bytes()) != self.question_hash
            || canonical(&self.manifest, text)? != request.body
        {
            return Err(denied());
        }
        body["contents"] = json!([
            {"role":"user","parts":[{"text":self.previous.as_str()}]},
            {"role":"model","parts":[{"text":self.response.as_str()}]},
            {"role":"user","parts":[{"text":text}]}
        ]);
        if !safe_fields(&body) {
            return Err(denied());
        }
        request.body.zeroize();
        request.body = body.to_string();
        Ok(())
    }
}

fn context(s: &OrchestrationStore, task: &str, now: i64) -> Result<Option<Arc<Context>>> {
    let marked: bool = s
        .conn
        .query_row(
            "SELECT json_type(spec_json,'$.geminiContext') IS NOT NULL
            OR EXISTS(SELECT 1 FROM settings WHERE key=?2)
         FROM tasks WHERE id=?1",
            params![task, key(task)],
            |r| r.get(0),
        )
        .map_err(|_| denied())?;
    let entry = s.gemini_contexts.get(task).and_then(|v| v.upgrade());
    if !marked && entry.is_none() {
        return Ok(None);
    }
    let active = entry.ok_or_else(denied)?;
    if !marked || active.task != task {
        return Err(denied());
    }
    active.valid(s, now)?;
    Ok(Some(active))
}

pub(in crate::orchestration) fn check_plan(
    s: &OrchestrationStore,
    task: &str,
    eligible: bool,
    now: i64,
) -> Result<()> {
    if let Some(saved) = context(s, task, now)? {
        let path = std::path::Path::new(s.conn.path().ok_or_else(denied)?)
            .parent()
            .ok_or_else(denied)?;
        let login =
            provider_accounts::login_for(s, path, ACCOUNT, None, now)?.ok_or_else(denied)?;
        if !eligible || login_stamp(&login)? != saved.login {
            return Err(denied());
        }
    }
    Ok(())
}

#[derive(Clone, PartialEq, Eq)]
pub(in crate::orchestration::model_gateway) struct Binding {
    pub(in crate::orchestration::model_gateway) review: String,
    pub(in crate::orchestration::model_gateway) expires: i64,
}

pub(in crate::orchestration::model_gateway) fn binding(
    s: &OrchestrationStore,
    bound: &Bound,
) -> Result<Option<Binding>> {
    let Some(pair) = context(s, &bound.task, now_ms())? else {
        return Ok(None);
    };
    if pair.manifest != bound.manifest
        || pair.epoch != bound.epoch
        || pair.run != bound.run
        || selected(s, bound.owner()?.as_ref(), &bound.dispatch)? != pair.login
    {
        return Err(denied());
    }
    Ok(Some(Binding {
        review: pair.binding.clone(),
        expires: pair.expires,
    }))
}

pub(super) fn attach(bound: &Bound, access: &Access, request: &mut Projection) -> Result<()> {
    let Some(proof) = access
        .gemini_input
        .as_ref()
        .and_then(|pin| pin.context.as_ref())
    else {
        return Ok(());
    };
    let owner = bound.owner()?;
    let store = owner.store_guard()?;
    let saved = context(&store, &bound.task, now_ms())?.ok_or_else(denied)?;
    if saved.binding != proof.review
        || saved.expires != proof.expires
        || saved.manifest != bound.manifest
        || !bound.manifest.dialog()
        || saved.run != bound.run
        || saved.epoch != bound.epoch
        || bound.access(&store)? != *access
    {
        return Err(denied());
    }
    saved.extend(request)
}

struct Source {
    project: String,
    base: String,
    objective: String,
    limit: String,
    login: String,
    review: String,
}

fn source(
    s: &OrchestrationStore,
    b: &Bound,
    access: &Access,
    review: &str,
    answer: &str,
) -> Result<Source> {
    if !b.manifest.dialog()
        || access
            .gemini_input
            .as_ref()
            .ok_or_else(denied)?
            .context
            .is_some()
        || !plain(answer, 32768)
        || !safe_fields(&json!({"text":answer}))
    {
        return Err(denied());
    }
    let (project, base, objective): (String, String, String) = s
        .conn
        .query_row(
            "SELECT project_id,base_ref,objective FROM runs WHERE id=?1 AND state='active'
          AND coordinator_principal='desktop-human' AND lead_agent='ACP · Gemini'",
            [&b.run],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|_| denied())?;
    let ceiling = access
        .ceiling
        .as_ref()
        .filter(|c| c.requests == 1)
        .ok_or_else(denied)?;
    let limit = ceiling.total_nano_usd.clone();
    let login = selected(s, b.owner()?.as_ref(), &b.dispatch)?;
    let proof = digest(
        json!([
            POLICY,
            review,
            b.task,
            access.account,
            project,
            base,
            objective,
            answer,
            login,
            b.manifest.rotation_scope(),
            limit
        ])
        .to_string()
        .as_bytes(),
    );
    Ok(Source {
        project,
        base,
        objective,
        limit,
        login,
        review: proof,
    })
}

pub(super) fn offer(
    s: &OrchestrationStore,
    b: &Bound,
    access: &Access,
    review: &str,
    answer: &str,
) -> Result<Option<Value>> {
    // A rotated login can prevent a new plan without removing the ordinary
    // right to record the result from the original dispatch.
    let Ok(original) = source(s, b, access, review, answer) else {
        return Ok(None);
    };
    Ok(Some(
        json!({"review":original.review,"prompt":original.objective,"limitNano":original.limit}),
    ))
}

pub(super) fn prepare(
    s: &mut OrchestrationStore,
    b: &Bound,
    access: &Access,
    review: &str,
    operation: &str,
    answer: &str,
    expires: i64,
    next: &Next,
) -> Result<(Arc<Context>, Value)> {
    if s.conn.is_autocommit()
        || !next.approve_limit
        || !next.share_pair
        || !next.create_plan
        || next.question.trim() != next.question
        || !plain(&next.question, 4096)
        || !safe_fields(&json!({"text":next.question}))
        || next.question == answer
    {
        return Err(denied());
    }
    let parent = source(s, b, access, review, answer)?;
    if next.limit_nano != parent.limit || next.review != parent.review {
        return Err(denied());
    }
    let owner = b.owner()?;
    let timer = tokio::runtime::Handle::try_current().map_err(|_| denied())?;
    let stop = owner.model_reviews.child()?;
    let now = now_ms();
    s.gemini_contexts.retain(|_, entry| {
        entry
            .upgrade()
            .is_some_and(|c| c.expires > now && !c.stop.is_cancelled())
    });
    if s.gemini_contexts.len() >= 16 || expires <= now {
        return Err(denied());
    }
    let input = CreateRunParams {
        project_id: parent.project,
        base_ref: parent.base,
        objective: next.question.clone(),
        lead_agent: "ACP · Gemini".into(),
        policy_ref: None,
    };
    let (run, task, _) =
        s.create_scoped_plan("desktop-human", &input, &["model.request".to_owned()], now)?;
    s.narrow_plan_scope(&run, &["worktree:read".into(), "model.request".into()])?;
    let limit = parent.limit.parse::<u128>().map_err(|_| denied())?;
    let scope = format!("run:{run}");
    s.set_budget_policy(&scope, limit, None, now)?;
    run_budget::configure(
        s,
        &scope,
        limit,
        &json!({"turnMode":"strict","turnNano":parent.limit}),
    )?;
    let id = uuid::Uuid::new_v4().to_string();
    let binding = digest(
        json!([
            POLICY,
            s.generation(),
            owner.instance_id(),
            b.epoch,
            parent.review,
            run,
            task,
            next.question,
            id,
            operation,
            expires
        ])
        .to_string()
        .as_bytes(),
    );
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
            params![key(&task), audit, now],
        )
        .map_err(|_| denied())?;
    s.conn
        .execute(
            "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
        VALUES(?1,'desktop:main',?2,'confirmed',?3,?4)",
            params![id, POLICY, audit, now],
        )
        .map_err(|_| denied())?;
    let pair = Arc::new(Context {
        task: task.clone(),
        run: run.clone(),
        source_task: b.task.clone(),
        source_operation: operation.into(),
        operation: id,
        binding: binding.clone(),
        question_hash: digest(next.question.as_bytes()),
        previous: Zeroizing::new(parent.objective),
        response: Zeroizing::new(answer.into()),
        limit: parent.limit.clone(),
        login: parent.login,
        manifest: b.manifest.clone(),
        epoch: b.epoch,
        expires,
        stop,
        timer,
    });
    s.gemini_contexts
        .insert(task.clone(), Arc::downgrade(&pair));
    Ok((
        pair,
        json!({"status":"planned","review":next.review,"contextReview":binding,
        "runId":run,"taskId":task,"question":next.question,"expiresAtMs":expires,"limitNano":parent.limit}),
    ))
}
