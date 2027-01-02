//! Only a personal main-window decision may assign a subordinate coordinator.
//! Each dedicated pair can create one ordinary, same-adapter read-only child.
//! The original root grant, budget and desktop approval remain authoritative.
use super::{AUDIENCE, Result, amount, check_status, review, status_scope};
use crate::orchestration::{
    acp_peer,
    authority::{self, BoundCaller},
    contract::{
        AuthenticatedPrincipal, CreateTaskParams, ErrorCode, OrchestrationError, PrincipalRole,
    },
    executor::EphemeralSecretFilter,
    grant_lineage,
    search_projection::restricted,
    store::OrchestrationStore,
};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[path = "delegate_alternate.rs"]
pub(in crate::orchestration) mod alternate;
#[path = "delegate_siblings.rs"]
mod siblings;
#[path = "delegate_unused.rs"]
pub(in crate::orchestration) mod unused;

const SCOPE: [&str; 2] = ["worktree:read", "delegate.task"];
const POLICY: &str = "delegate.subCoordinator.v1";

pub(in crate::orchestration) fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.delegatePlanChanged",
    )
}

fn digest(data: Value) -> String {
    hex::encode(Sha256::digest(data.to_string()))
}

fn key(root: &str) -> String {
    format!("delegate.plan.v1.branch.{root}")
}

pub(in crate::orchestration) fn nested(s: &OrchestrationStore, id: &str) -> Result<bool> {
    s.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM tasks WHERE id=?1 AND (
            (parent_task_id IS NOT NULL AND role='coordinator') OR json_type(spec_json,'$.subCoordinator') IS NOT NULL))",[id],|r|r.get(0)
    ).map_err(|_|denied())
}

struct Root {
    run: String,
    agent: String,
    dispatch: String,
    grant: String,
    lineage: String,
    decision: String,
    view: Value,
    settlement: Option<String>,
    confirmation: Option<String>,
    has_closed: bool,
    has_unused: bool,
    previous: Vec<String>,
}

enum Projection {
    Offer(Box<Root>),
    History(Value),
}

fn projection(s: &OrchestrationStore, parent: &str, now: i64) -> Result<Projection> {
    if !cfg!(target_os = "linux") {
        return Err(denied());
    }
    check_status(s, parent)?;
    let original = review(s, parent, false)?;
    let (run,agent,dispatch,revision,expires,scope):(String,String,String,String,i64,String)=s.conn.query_row(
        "SELECT r.id,t.agent_id,d.id,CAST(t.revision AS TEXT),g.expires_at,t.requested_scope_json
           FROM tasks t JOIN runs r ON r.id=t.run_id
           JOIN dispatches d ON d.id=t.active_dispatch_id AND d.task_id=t.id
           JOIN grants g ON g.id=d.grant_set_id AND g.dispatch_id=d.id
          WHERE t.id=?1 AND r.coordinator_principal='desktop-human' AND r.state='active'
            AND t.depth=0 AND t.parent_task_id IS NULL AND t.role='coordinator' AND t.state='running'
            AND d.agent_id=t.agent_id AND d.environment_id='local' AND d.slot_held=1 AND d.state='active'
            AND d.submission='accepted' AND d.epoch=1 AND d.attempt_seq=1 AND d.fenced_at IS NULL
            AND g.parent_grant_id IS NULL AND g.revoked_at IS NULL AND g.expires_at>?2
            AND NOT EXISTS (SELECT 1 FROM approvals a WHERE a.dispatch_id=d.id AND a.state='open')
            AND NOT EXISTS (SELECT 1 FROM questions q WHERE q.dispatch_id=d.id AND q.status='open')
            AND NOT EXISTS (SELECT 1 FROM sessions a WHERE a.dispatch_id=d.id
                 AND (a.context_generation<>d.epoch OR a.liveness<>'live' OR a.foreground_state<>'running'))
            AND EXISTS (SELECT 1 FROM budget_reservations b WHERE b.scope_key='run:'||r.id
                 AND b.dispatch_id=d.id AND turn_id='turn-1' AND state='reserved' AND reserved_nano=?3)",
        params![parent,now,original.budget.turn_nano],
        |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?))
    ).map_err(|_|denied())?;
    if !status_scope(&serde_json::from_str::<Vec<String>>(&scope).map_err(|_| denied())?) {
        return Err(denied());
    }
    acp_peer::check_claim(s, parent, &agent)?;
    let caller = BoundCaller {
        task_id: parent.into(),
        task_role: "coordinator".into(),
        run_id: run.clone(),
        dispatch_id: dispatch.clone(),
    };
    let grant = authority::delegation_grant(s, &caller, &SCOPE.map(str::to_owned), now)?;
    let lineage = grant_lineage::dispatch_binding(s, &run, &dispatch, now)?;
    let policy = s.query_budget_status(&format!("run:{run}"))?;
    let limit = amount(&original.budget.limit_nano)?;
    let turn = amount(&original.budget.turn_nano)?;
    let committed = amount(&policy.total_committed_nano)?;
    if policy.unknown_nano != "0"
        || policy.previous_period_unresolved
        || committed < turn
        || committed > limit
    {
        return Err(denied());
    }
    let siblings = siblings::read(s, parent, &run, &agent, &original.budget.turn_nano, now)?;
    let mut view = json!({
        "review":null,"parentTaskId":parent,"dispatchId":dispatch,"revision":revision,
        "agentId":agent,"runId":run,"expiresAtMs":expires,"turnNano":original.budget.turn_nano,
        "limitNano":original.budget.limit_nano,"committedNano":policy.total_committed_nano
    });
    if let Some(reason) = siblings.history_reason(limit, committed, turn)? {
        view.as_object_mut().ok_or_else(denied)?.remove("review");
        return siblings
            .history(s, view, reason, now)
            .map(Projection::History);
    }
    if policy.blocked || committed + 2 * turn > limit {
        return Err(denied());
    }
    view["review"] = json!(digest(json!([
        POLICY,
        s.generation(),
        parent,
        run,
        dispatch,
        revision,
        agent,
        original.digest,
        grant,
        lineage,
        policy.total_committed_nano,
        expires
    ])));
    let has_closed = siblings.has_closed();
    let has_unused = siblings.has_unused();
    let settlement = siblings.settlement();
    let confirmation = siblings.confirmation();
    let previous = siblings.disclose(&mut view);
    Ok(Projection::Offer(Box::new(Root {
        run,
        agent,
        dispatch,
        grant,
        lineage,
        decision: original.digest,
        view,
        settlement,
        confirmation,
        has_closed,
        has_unused,
        previous,
    })))
}

pub(super) fn preview(
    s: &OrchestrationStore,
    parent: &str,
    now: i64,
) -> Result<(&'static str, Value, Option<Value>)> {
    let root = match projection(s, parent, now)? {
        Projection::History(history) => return Ok(("coordinatorHistory", history, None)),
        Projection::Offer(root) => *root,
    };
    let key = if root.previous.is_empty() {
        "subCoordinator"
    } else {
        "additionalCoordinator"
    };
    let alternative = alternate::candidate(s, &root, now)
        .ok()
        .map(|(_, view)| view);
    Ok((key, root.view, alternative))
}

fn valid_title(title: &str) -> bool {
    !title.is_empty()
        && title.trim() == title
        && title.len() <= 512
        && !title.chars().any(|c| {
            c.is_control()
                || matches!(c,'\u{061c}'|'\u{200b}'..='\u{200f}'|'\u{2060}'..='\u{206f}'|'\u{feff}')
        })
        && !restricted(title, &EphemeralSecretFilter::new(0, vec![]))
        && !title.contains("AIza")
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Record {
    parent: String,
    dispatch: String,
    grant: String,
    lineage: String,
    root_review: String,
    child: String,
    specification: String,
    approval: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    alternate: Option<alternate::Assignment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    previous: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    leaf_policy: Option<String>,
    at: i64,
}

impl Record {
    fn audit(&self, generation: &str) -> String {
        json!({"binding":digest(json!([generation,POLICY,self])),"depth":1,"children":1})
            .to_string()
    }

    fn operation(&self) -> String {
        if self.previous.is_empty() {
            format!("{POLICY}.{}", self.parent)
        } else {
            format!("{POLICY}.sibling.{}", self.child)
        }
    }

    fn storage_key(&self) -> String {
        if self.previous.is_empty() {
            key(&self.parent)
        } else {
            siblings::key(&self.parent, &self.child)
        }
    }
}

type Created = (String, String, u64);

pub(in crate::orchestration) fn create(
    s: &mut OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    p: &CreateTaskParams,
    now: i64,
    insert: impl FnOnce(&mut OrchestrationStore, &CreateTaskParams, &str) -> Result<Created>,
) -> Result<Created> {
    if s.conn.is_autocommit()
        || principal.role != PrincipalRole::Human
        || principal.subject != "desktop-human"
        || principal.channel != "desktop:main"
        || principal.audience != "taomni.orchestration.desktop"
        || principal.device_id.as_deref() != Some("local-desktop")
        || principal.run_id.is_some()
        || principal.dispatch_id.is_some()
        || principal.epoch.is_some()
        || !p.depends_on.is_empty()
        || p.branch.is_some()
        || p.requested_scope != SCOPE
        || !valid_title(&p.title)
    {
        return Err(denied());
    }
    let parent = p.parent_task_id.as_deref().ok_or_else(denied)?;
    // A history snapshot has no approval digest. Even a copied former
    // review cannot convert it into the authority for another branch.
    let Projection::Offer(root) = projection(s, parent, now)? else {
        return Err(denied());
    };
    let root = *root;
    let mut approved =
        json!({"delegateUnder":{"review":root.view,"confirmed":true,"oneReadOnlyChild":true}});
    if !root.previous.is_empty() {
        approved["delegateUnder"]["reviewedSiblings"] = json!(true);
    }
    if root.has_closed {
        approved["delegateUnder"]["reviewedClosedBranches"] = json!(true);
    }
    if root.has_unused {
        approved["delegateUnder"]["reviewedUnusedAssignments"] = json!(true);
    }
    if root.settlement.is_some() {
        approved["delegateUnder"]["reviewedSettlements"] = json!(true);
    }
    let alternate = if root.agent == p.agent_id {
        None
    } else {
        let (assignment, view) = alternate::candidate(s, &root, now)?;
        if assignment.target != p.agent_id {
            return Err(denied());
        }
        approved["delegateUnder"]["alternate"] = view;
        approved["delegateUnder"]["approvedAgent"] = json!(true);
        approved["delegateUnder"]["approvedLogin"] = json!(true);
        Some(assignment)
    };
    if root.run != p.run_id || p.spec != approved {
        return Err(denied());
    }
    let mut child = p.clone();
    child.spec = json!({"objective":p.title,"strictBudget":true});
    if p.agent_id == "acp-v2" {
        child.spec["acpPeerRef"] = json!(acp_peer::Pin::configured()?.binding());
    }
    // Use the same inheritance, delegation ceiling and initial reserve as
    // ordinary tasks. Only the human can assign the narrower coordinator
    // role, after reservation and inside this same write transaction.
    let created = insert(s, &child, &root.grant)?;
    if created.1!="ready" || s.conn.execute(
        "UPDATE tasks SET role='coordinator',spec_json=json_set(spec_json,'$.role','coordinator','$.subCoordinator',1)
          WHERE id=?1 AND parent_task_id=?2 AND depth=1 AND role='worker' AND active_dispatch_id IS NULL
            AND EXISTS(SELECT 1 FROM budget_reservations b WHERE b.dispatch_id=?1 AND b.turn_id='delegate-init'
               AND b.state='reserved' AND b.scope_key='run:'||?3 AND b.reserved_nano=?4)",
        params![created.0,parent,root.run,root.view["turnNano"].as_str().ok_or_else(denied)?]
    ).map_err(|_|denied())?!=1 {return Err(denied());}
    let record = Record {
        parent: parent.into(),
        dispatch: root.dispatch,
        grant: root.grant,
        lineage: root.lineage,
        root_review: root.decision,
        child: created.0.clone(),
        at: now,
        approval: digest(approved),
        previous: root.previous,
        leaf_policy: Some(unused::POLICY.into()),
        specification: specification(s, &created.0, parent, alternate.as_ref())?,
        alternate,
    };
    s.conn
        .execute(
            "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)",
            params![record.storage_key(), json!(record).to_string(), now],
        )
        .map_err(|_| denied())?;
    s.conn
        .execute(
            "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
         VALUES(?1,'desktop:main',?2,'approved',?3,?4)",
            params![
                record.operation(),
                POLICY,
                record.audit(s.generation()),
                now
            ],
        )
        .map_err(|_| denied())?;
    unused::issue(s, &record)?;
    verify(s, &created.0, now)?;
    if let Some(expected) = root.confirmation {
        siblings::confirm(s, parent, &root.view, &created.0, &expected, now)?;
    }
    Ok(created)
}

fn specification(
    s: &OrchestrationStore,
    task: &str,
    parent: &str,
    assignment: Option<&alternate::Assignment>,
) -> Result<String> {
    let raw:String=s.conn.query_row(
        "SELECT json_array(c.id,c.run_id,c.title,c.agent_id,c.branch,c.requested_scope_json,
                   c.spec_json,c.created_at,c.role,c.depth,p.id,dt.grant_id)
         FROM tasks c JOIN tasks p ON p.id=c.parent_task_id AND p.run_id=c.run_id
         JOIN delegated_tasks dt ON dt.task_id=c.id
         WHERE c.id=?1 AND p.id=?2 AND c.role='coordinator' AND c.depth=1 AND p.depth=0
            AND c.agent_id=coalesce(?3,p.agent_id) AND json_extract(c.spec_json,'$.objective')=c.title
            AND json_extract(c.spec_json,'$.role')='coordinator' AND json_extract(c.spec_json,'$.subCoordinator')=1
            AND c.requested_scope_json='[\"worktree:read\",\"delegate.task\"]'
            AND NOT EXISTS (SELECT 1 FROM task_deps WHERE task_id=c.id)",
        params![task,parent,assignment.map(|a|a.target.as_str())],|r|r.get(0)
    ).map_err(|_|denied())?;
    Ok(digest(json!([s.generation(), raw])))
}

pub(in crate::orchestration) fn verify(s: &OrchestrationStore, task: &str, now: i64) -> Result<()> {
    if !cfg!(target_os = "linux") {
        return Err(denied());
    }
    verified(s, task, now).map(|_| ())
}

fn verified(s: &OrchestrationStore, task: &str, now: i64) -> Result<Record> {
    let (raw,run,parent,agent,key,lead):(String,String,String,String,String,String)=s.conn.query_row(
        "SELECT a.value_json,c.run_id,c.parent_task_id,c.agent_id,a.key,p.agent_id FROM tasks c
         JOIN tasks p ON p.id=c.parent_task_id AND p.run_id=c.run_id AND p.role='coordinator'
         JOIN settings a ON a.key IN ('delegate.plan.v1.branch.'||c.parent_task_id,
            'delegate.plan.v1.sibling.'||c.parent_task_id||'.'||c.id) AND json_extract(a.value_json,'$.child')=c.id
         JOIN delegated_tasks dt ON dt.task_id=c.id
         JOIN dispatches d ON d.task_id=c.parent_task_id AND d.id=json_extract(a.value_json,'$.dispatch')
         JOIN grants g ON g.id=d.grant_set_id AND g.dispatch_id=d.id AND g.id=dt.grant_id AND g.run_id=c.run_id
         WHERE c.id=?1 AND d.epoch=1 AND d.attempt_seq=1 AND d.agent_id=p.agent_id AND d.environment_id='local'
           AND d.submission='accepted' AND g.parent_grant_id IS NULL AND json_extract(a.value_json,'$.grant')=g.id
           AND a.updated_at=json_extract(a.value_json,'$.at') AND a.updated_at=c.created_at
           AND NOT EXISTS(SELECT 1 FROM dispatches x WHERE x.task_id=c.id AND (x.attempt_seq<>1 OR x.environment_id<>'local'))",
        [task],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?))
    ).map_err(|_|denied())?;
    let record: Record = serde_json::from_str(&raw).map_err(|_| denied())?;
    check_status(s, &parent)?;
    if record
        .leaf_policy
        .as_deref()
        .is_some_and(|p| p != unused::POLICY)
        || record.child != task
        || record.storage_key() != key
        || !siblings::valid_predecessors(&record)
        || record.parent != parent
        || record.at > now
        || record.at <= 0
        || record.root_review != review(s, &parent, false)?.digest
        || record.specification != specification(s, task, &parent, record.alternate.as_ref())?
        || record.lineage != grant_lineage::dispatch_binding(s, &run, &record.dispatch, now)?
        || json!(record).to_string() != raw
    {
        return Err(denied());
    }
    let audit: bool = s
        .conn
        .query_row(
            "SELECT COUNT(*)=1 AND SUM(CASE WHEN actor='desktop:main' AND policy=?2
           AND decision='approved' AND result=?3 AND created_at=?4 THEN 1 ELSE 0 END)=1
           FROM audit_log WHERE operation_id=?1",
            params![
                record.operation(),
                POLICY,
                record.audit(s.generation()),
                record.at
            ],
            |r| r.get(0),
        )
        .map_err(|_| denied())?;
    if !audit {
        return Err(denied());
    }
    if let Some(assignment) = &record.alternate {
        assignment.recheck(s, &lead, &agent, now)?;
    } else if lead != agent {
        return Err(denied());
    }
    acp_peer::check_claim(s, &parent, &lead)?;
    acp_peer::check_claim(s, task, &agent)?;
    Ok(record)
}

pub(in crate::orchestration) fn leaf(
    s: &OrchestrationStore,
    actor: &AuthenticatedPrincipal,
    caller: &BoundCaller,
    p: &CreateTaskParams,
    now: i64,
) -> Result<()> {
    if !nested(s, &caller.task_id)? {
        return Ok(());
    }
    verify(s, &caller.task_id, now)?;
    if actor.audience != AUDIENCE
        || actor.channel != "local-ipc"
        || actor.subject != format!("coordinator:{}", caller.task_id)
        || p.parent_task_id.as_deref() != Some(caller.task_id.as_str())
        || !p.depends_on.is_empty()
        || p.branch.is_some()
        || p.requested_scope != ["worktree:read"]
        || !valid_title(&p.title)
    {
        return Err(denied());
    }
    let mut expected = json!({"objective":p.title,"strictBudget":true});
    if p.agent_id == "acp-v2" {
        expected["acpPeerRef"] = json!(acp_peer::Pin::configured()?.binding());
    }
    if p.spec != expected {
        return Err(denied());
    }
    let available:bool=s.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM tasks t JOIN dispatches d ON d.id=t.active_dispatch_id AND d.task_id=t.id
            JOIN delegated_tasks dt ON dt.task_id=t.id JOIN grants g ON g.id=d.grant_set_id AND g.dispatch_id=d.id
            WHERE t.id=?1 AND t.run_id=?2 AND d.id=?3 AND t.agent_id=?4 AND d.agent_id=t.agent_id AND d.state='active'
            AND d.submission='accepted' AND d.slot_held=1 AND d.attempt_seq=1 AND d.epoch=1
            AND g.parent_grant_id=dt.grant_id AND g.run_id=t.run_id
            AND NOT EXISTS (SELECT 1 FROM tasks c WHERE c.parent_task_id=t.id))",
        params![caller.task_id,caller.run_id,caller.dispatch_id,p.agent_id],|r|r.get(0)
    ).map_err(|_|denied())?;
    if !available {
        return Err(denied());
    }
    Ok(())
}
