//! Personally approved local branch names. A worker can read its existing
//! git.branch result but can never obtain this repository-wide projection.
use super::{
    AuthenticatedPrincipal, ErrorCode, GrantScope, OrchestrationError, OrchestrationStore, Path,
    PathBuf, SensitivityLabel, Target, Value, authorize_domain_action, denied, is_desktop_human,
    json, params, store_msg_err, target,
};
use crate::orchestration::{
    contract::{CreateRunParams, PrincipalRole},
    domain_auth::resolve_caller_grant_and_root,
    grant_lineage,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

mod refs;
pub(super) use refs::registration_packed;
pub(in crate::orchestration) const ACTION: &str = "git.list_branches";
const PAGE: usize = 16;
type Result<T> = std::result::Result<T, OrchestrationError>;

fn changed() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::PreviewStale,
        false,
        "orch.error.branchIdentityChanged",
    )
}

fn fingerprint(value: &Value) -> String {
    hex::encode(Sha256::digest(value.to_string()))
}

pub(in crate::orchestration) fn pin_plan(
    store: &OrchestrationStore,
    subject: &str,
    input: &CreateRunParams,
    actions: &[String],
    run: &str,
    task: &str,
) -> Result<()> {
    if subject != "desktop-human"
        || actions.len() != 1
        || actions[0] != ACTION
        || !matches!(input.lead_agent.as_str(), "Claude Code" | "Codex")
    {
        return Err(denied());
    }
    let (root, oid): (String, String) = store
        .conn
        .query_row(
            "SELECT pinned_repo_root,pinned_base_commit FROM runs
          WHERE id=?1 AND coordinator_principal=?2 AND project_id=?3 AND base_ref=?4",
            params![run, subject, input.project_id.trim(), input.base_ref.trim()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|_| denied())?;
    if !Path::new(&root).is_absolute() || root != input.project_id.trim() {
        return Err(denied());
    }
    let pin = refs::repository(Path::new(&root), &oid)?.1;
    let updated=store.conn.execute(
        "UPDATE tasks SET spec_json=json_set(spec_json,'$.branchListPin',?3)
        WHERE id=?1 AND run_id=?2 AND parent_task_id IS NULL AND active_dispatch_id IS NULL
          AND json_extract(spec_json,'$.planOnly')=1 AND json_type(spec_json,'$.branchListPin') IS NULL",
        params![task,run,pin]
    ).map_err(|_|denied())?;
    if updated != 1 {
        return Err(denied());
    }
    Ok(())
}

struct Plan {
    repo: PathBuf,
    base: String,
    pin: String,
    proof: String,
}

// Grant only the root task for the exact execution plan. A manually written
// task spec alone cannot mint the separate personal approval in settings.
fn plan(s: &OrchestrationStore, run: &str, task: &str, approved: bool) -> Result<Plan> {
    let (repo,base,pin,details):(String,String,String,String)=s.conn.query_row(
        "SELECT r.pinned_repo_root,r.pinned_base_commit,json_extract(t.spec_json,'$.branchListPin'),
            json_array(t.id,t.run_id,t.agent_id,t.requested_scope_json,r.project_id,r.base_ref,r.coordinator_principal)
         FROM tasks t JOIN runs r ON t.run_id=r.id
         WHERE t.id=?1 AND r.id=?2 AND r.state='active' AND r.coordinator_principal='desktop-human'
          AND t.parent_task_id IS NULL AND t.agent_id=r.lead_agent AND t.agent_id IN ('Claude Code','Codex')
          AND json_extract(t.spec_json,'$.planOnly')=?3
          AND json_extract(t.spec_json,'$.pinnedBaseCommit')=r.pinned_base_commit
          AND json_extract(t.spec_json,'$.projectId')=r.project_id AND r.project_id=r.pinned_repo_root
          AND json_extract(t.spec_json,'$.baseRef')=r.base_ref
          AND json_array_length(t.requested_scope_json)=2
          AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value=?4)
          AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read')
          AND ((?3=1 AND t.active_dispatch_id IS NULL)
            OR (?3=0 AND json_extract(t.spec_json,'$.approvedBy')='desktop-human'
                AND json_type(t.spec_json,'$.cancelledBy') IS NULL))",
         params![task, run, !approved,ACTION],
         |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))
    ).map_err(|_|denied())?;
    let repo = PathBuf::from(repo);
    if refs::repository(&repo, &base)?.1 != pin {
        return Err(changed());
    }
    let proof = fingerprint(&json!([
        "taomni.git.branch-plan.v1",
        s.generation(),
        details,
        pin,
        base
    ]));
    Ok(Plan {
        repo,
        base,
        pin,
        proof,
    })
}

pub(in crate::orchestration) fn enforce_scope(
    store: &OrchestrationStore,
    run: &str,
    scope: Option<&[String]>,
) -> Result<()> {
    let requested: bool = store
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks t,json_each(t.requested_scope_json) a
           WHERE t.run_id=?1 AND json_extract(t.spec_json,'$.planOnly')=1 AND a.value=?2)",
            params![run, ACTION],
            |r| r.get(0),
        )
        .map_err(|_| denied())?;
    let selected = scope.is_some_and(|items| items.iter().any(|s| s == ACTION));
    if requested != selected
        || (selected
            && scope.is_none_or(|items| {
                items.len() != 2 || !items.iter().any(|s| s == "worktree:read")
            }))
    {
        return Err(denied());
    }
    Ok(())
}

pub(in crate::orchestration) fn remember(
    s: &OrchestrationStore,
    run: &str,
    tasks: &[String],
    now: i64,
) -> Result<()> {
    let [task] = tasks else {
        return Err(denied());
    };
    let pending = plan(s, run, task, false)?;
    let n=s.conn.execute(
        "INSERT INTO settings(key,value_json,updated_at) VALUES('git.branches.plan.v1.'||?1,?2,?3)",
        params![task,json!(pending.proof).to_string(),now]
    ).map_err(|_|denied())?;
    if n != 1 {
        return Err(denied());
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Cursor {
    offset: usize,
    proof: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Query {
    action: String,
    run_id: String,
    task_id: String,
    dispatch_id: String,
    confirmed: bool,
    cursor: Option<Cursor>,
}

#[derive(PartialEq, Eq)]
struct Binding {
    selected: Target,
    grant: GrantScope,
    lineage: String,
    pin: String,
    stamp: String,
}

fn bind(
    s: &OrchestrationStore,
    owner: &AuthenticatedPrincipal,
    query: &Query,
    epoch: u64,
    now: i64,
) -> Result<Binding> {
    if !is_desktop_human(owner)
        || owner.channel != "desktop:main"
        || owner.subject != "desktop-human"
        || owner.audience != "taomni.orchestration.desktop"
        || owner.device_id.as_deref() != Some("local-desktop")
        || query.action != ACTION
        || !query.confirmed
    {
        return Err(denied());
    }
    let args = json!({"action":ACTION,"runId":query.run_id,"taskId":query.task_id,"dispatchId":query.dispatch_id});
    let selected = target(s, owner, &args, now)?;
    let verified = plan(s, &query.run_id, &query.task_id, true)?;
    if verified.repo != selected.repo || verified.base != selected.base {
        return Err(denied());
    }
    let approved:bool=s.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM tasks t JOIN settings z ON z.key='git.branches.plan.v1.'||t.id
           JOIN dispatches d ON d.id=t.active_dispatch_id AND d.task_id=t.id
           WHERE t.id=?1 AND d.id=?2 AND d.environment_id='local' AND t.agent_id=d.agent_id
              AND z.value_json=?3 AND json_extract(t.spec_json,'$.approvedAtMs')=z.updated_at)",
        params![query.task_id,query.dispatch_id,json!(verified.proof).to_string()], |r|r.get(0)
    ).map_err(|_|denied())?;
    if !approved {
        return Err(denied());
    }
    // Use the same live grant lookup as fs.list. The executor remains the
    // desktop owner. This key cannot be submitted as a worker credential.
    let verifier = AuthenticatedPrincipal {
        role: PrincipalRole::Worker,
        device_id: None,
        run_id: Some(selected.run.clone()),
        dispatch_id: Some(selected.dispatch.clone()),
        epoch: Some(u64::try_from(selected.epoch).map_err(|_| denied())?),
        ..owner.clone()
    };
    let (grant, root) =
        resolve_caller_grant_and_root(s, &verifier, ACTION, None, epoch, false, now)?;
    if root.as_deref().map(Path::new) != Some(selected.worktree.as_path()) {
        return Err(denied());
    }
    for (action, label, destination) in [
        (ACTION, SensitivityLabel::Internal, "local:workspace"),
        ("worktree:read", SensitivityLabel::Public, "local"),
    ] {
        authorize_domain_action(
            s,
            &grant,
            action,
            &[label],
            destination,
            Some(&selected.worktree),
            epoch,
            now,
        )?;
    }
    let lineage = grant_lineage::dispatch_binding(s, &selected.run, &selected.dispatch, now)?;
    Ok(Binding {
        selected,
        grant,
        lineage,
        pin: verified.pin,
        stamp: verified.proof,
    })
}

fn observe(
    s: &OrchestrationStore,
    owner: &AuthenticatedPrincipal,
    args: &Value,
    epoch: u64,
    now: i64,
) -> Result<(Target, Value)> {
    let query: Query = serde_json::from_value(args.clone()).map_err(|_| denied())?;
    let offset = query.cursor.as_ref().map_or(0, |c| c.offset);
    if let Some(c) = &query.cursor
        && (!(PAGE..1024).contains(&offset) || offset % PAGE != 0 || c.proof.len() != 64)
    {
        return Err(denied());
    }
    let first = bind(s, owner, &query, epoch, s.authorization_now(now))?;
    let deadline = Instant::now() + Duration::from_millis(750);
    let snapshot = refs::observe(&first.selected, &first.pin, epoch, deadline)?;
    if refs::observe(&first.selected, &first.pin, epoch, deadline)? != snapshot
        || bind(s, owner, &query, epoch, s.authorization_now(now))? != first
    {
        return Err(changed());
    }
    let selected = first.selected;
    let key = fingerprint(&json!([
        "taomni.git.branches.v1",
        s.generation(),
        epoch,
        owner.subject,
        owner.channel,
        owner.audience,
        selected.run,
        selected.task,
        selected.dispatch,
        selected.epoch,
        selected.worktree,
        selected.branch,
        first.stamp,
        first.grant,
        first.lineage,
        snapshot.revision
    ]));
    let cursor = |n: usize| fingerprint(&json!(["taomni.git.branches.cursor.v1", key, n]));
    let total = snapshot.names.len();
    if offset >= total || query.cursor.is_some_and(|v| v.proof != cursor(offset)) {
        return Err(changed());
    }
    let entries = snapshot
        .names
        .iter()
        .skip(offset)
        .take(PAGE)
        .map(|name| json!({"name":name,"current":*name==selected.branch}))
        .collect::<Vec<_>>();
    let end = offset + entries.len();
    let next = (end < total).then(|| json!({"offset":end,"proof":cursor(end)}));
    let view = json!({"action":ACTION,"runId":selected.run,"taskId":selected.task,"dispatchId":selected.dispatch,
        "review":fingerprint(&json!(["taomni.git.branches.view.v1",key])),
        "total":total,"offset":offset,"next":next,"entries":entries});
    Ok((selected, view))
}

pub(in crate::orchestration) fn read(
    s: &mut OrchestrationStore,
    owner: &AuthenticatedPrincipal,
    args: &Value,
    epoch: u64,
    now: i64,
) -> Result<Value> {
    let (selected, view) = observe(s, owner, args, epoch, now)?;
    s.append_event(
        Some(&selected.run),
        &selected.dispatch,
        selected.epoch,
        "git.local_branches_read",
        &json!({"taskId":selected.task,"dispatchId":selected.dispatch}),
        s.authorization_now(now),
    )
    .map_err(|e| store_msg_err(&e))?;
    Ok(view)
}

pub(in crate::orchestration) fn verify_release(
    s: &OrchestrationStore,
    owner: &AuthenticatedPrincipal,
    args: &Value,
    result: &Value,
    epoch: u64,
    now: i64,
) -> Result<()> {
    let (_, current) = observe(s, owner, args, epoch, now)?;
    if &current != result {
        return Err(changed());
    }
    Ok(())
}
