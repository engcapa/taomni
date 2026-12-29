//! One nonrecursive directory page on a live, explicitly authorized attempt.
//! A cursor binds an observation. It never authorizes a read or bypasses the
//! separate worktree, owner, grant lineage and release checks.
use super::{
    AuthenticatedPrincipal, ErrorCode, LIST, OrchestrationError, OrchestrationStore, Value, unix,
};
use crate::{
    orchestration::{
        executor::EphemeralSecretFilter, grant_lineage, scheduler::store_msg_err, search_projection,
    },
    viewer::ScopedRoot,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, OrchestrationError>;
const PAGE: usize = 32;

fn denied() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::ScopeDenied, false, "orch.error.fileListDenied")
}
fn changed() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::Conflict, true, "orch.error.fileListChanged")
}

fn safe(name: &str, filter: &EphemeralSecretFilter) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name.trim() == name
        && !name.ends_with('.')
        && !name.contains(['\\','/',':'])
        && !name.chars().any(|c| c.is_control() || matches!(c,
            '\u{061c}'|'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{feff}'
        ))
        && !search_projection::sensitive_name(name)
        && !search_projection::restricted(name,filter)
}

fn offset(args: &Value) -> Result<usize> {
    match (args.get("offset"), args.get("review")) {
        (None, None) => Ok(0),
        (Some(n), Some(token)) if token.as_str().is_some_and(|s| s.len() == 64) => n
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| (PAGE..1024).contains(n) && n.is_multiple_of(PAGE))
            .ok_or_else(denied),
        _ => Err(denied()),
    }
}

fn observe(
    store: &OrchestrationStore,
    caller: &AuthenticatedPrincipal,
    args: &Value,
    vault_epoch: u64,
    now: i64,
) -> Result<(unix::Target, Value)> {
    let now = store.authorization_now(now);
    let offset = offset(args)?;
    let path = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(denied)?;
    let filter = EphemeralSecretFilter::new(vault_epoch, vec![]);
    if args["action"] != LIST
        || path.len() > 1024
        || (path != "." && !path.split('/').all(|part| safe(part, &filter)))
    {
        return Err(denied());
    }
    let (target, grant) = unix::target(store, caller, args, now, vault_epoch)?;
    let approved: bool = store
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks t JOIN runs r ON r.id=t.run_id
             JOIN settings s ON s.key='directory.plan.v1.'||t.id
             WHERE t.id=?1 AND r.id=?2 AND t.parent_task_id IS NULL
               AND json_extract(t.spec_json,'$.planOnly')=0
               AND json_extract(t.spec_json,'$.approvedAtMs')=s.updated_at
               AND s.value_json=json_object('generation',?3,'run',t.run_id,'agent',t.agent_id,
                      'scope',t.requested_scope_json,'project',r.project_id,
                      'base',r.base_ref,'repo',r.pinned_repo_root,'commit',r.pinned_base_commit))",
            rusqlite::params![target.task, target.run, store.generation()],
            |row| row.get(0),
        )
        .map_err(|_| denied())?;
    if !approved {
        return Err(denied());
    }
    unix::authorize(store, &target, &grant, path, vault_epoch, now)?;
    let lineage = grant_lineage::dispatch_binding(store, &target.run, &target.dispatch, now)?;
    let root = ScopedRoot::new_exact_unix(&target.root).map_err(|_| denied())?;
    let snapshot = root
        .directory_snapshot_exact_unix(
            path,
            |leaf| safe(leaf, &filter),
            Instant::now() + Duration::from_millis(750),
        )
        .ok_or_else(denied)?;
    let review = hex::encode(Sha256::digest(
        json!([
            "taomni.fs.list.v1",
            store.generation(),
            vault_epoch,
            caller.subject,
            caller.role,
            caller.channel,
            caller.audience,
            target.run,
            target.task,
            target.dispatch,
            target.epoch,
            grant,
            lineage,
            path,
            snapshot.revision
        ])
        .to_string()
        .as_bytes(),
    ));
    if offset != 0 && (offset >= snapshot.entries.len() || args["review"] != review) {
        return Err(changed());
    }
    let rows: Vec<_> = snapshot
        .entries
        .iter()
        .skip(offset)
        .take(PAGE)
        .map(|row| {
            json!({
                "kind": if row.directory { "directory" } else { "regular-file" },
                "name":row.name,
            })
        })
        .collect();
    let next = (offset + rows.len() < snapshot.entries.len()).then_some(offset + rows.len());
    let fresh = store.authorization_now(now);
    let (current, current_grant) = unix::target(store, caller, args, fresh, vault_epoch)?;
    if target != current
        || grant != current_grant
        || lineage
            != grant_lineage::dispatch_binding(store, &current.run, &current.dispatch, fresh)?
    {
        return Err(changed());
    }
    unix::authorize(store, &current, &current_grant, path, vault_epoch, fresh)?;
    let view = json!({
        "action":LIST,"runId":target.run,"taskId":target.task,"dispatchId":target.dispatch,
        "path":path,"review":review,"offset":offset,"nextOffset":next,"entries":rows,
    });
    Ok((target, view))
}

pub(super) fn read(
    store: &mut OrchestrationStore,
    caller: &AuthenticatedPrincipal,
    args: &Value,
    vault_epoch: u64,
    now: i64,
) -> Result<Value> {
    let (target, view) = observe(store, caller, args, vault_epoch, now)?;
    store
        .append_event(
            Some(&target.run),
            &target.dispatch,
            target.epoch,
            "fs.list_read",
            &json!({"taskId":target.task,"dispatchId":target.dispatch,"actor":caller.subject}),
            store.authorization_now(now),
        )
        .map_err(|e| store_msg_err(&e))?;
    Ok(view)
}

pub(super) fn verify_release(
    store: &OrchestrationStore,
    caller: &AuthenticatedPrincipal,
    args: &Value,
    result: &Value,
    vault_epoch: u64,
    now: i64,
) -> Result<()> {
    let (_, fresh) = observe(store, caller, args, vault_epoch, now)?;
    if &fresh != result {
        return Err(changed());
    }
    Ok(())
}
