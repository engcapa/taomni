//! One nonrecursive directory page on a live, explicitly authorized attempt.
//! A cursor binds an observation. It never authorizes a read or bypasses the
//! separate worktree, owner, grant lineage and release checks.
use super::{
    AuthenticatedPrincipal, ErrorCode, LIST, OrchestrationError, OrchestrationStore, Value, limit,
    unix,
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

/// Filesystem-only capture, shared by the normal directory read and
/// explicit owner review. Never retain member names in the access record.
pub(super) struct Image {
    pub(super) view: Value,
    pub(super) revision: [u8; 32],
}

pub(super) struct Observation<'a> {
    pub(super) generation: &'a str,
    pub(super) target: &'a unix::Target,
    pub(super) grant: &'a crate::orchestration::policy::GrantScope,
    pub(super) lineage: &'a str,
    pub(super) vault_epoch: u64,
    pub(super) caller: &'a AuthenticatedPrincipal,
    pub(super) policy: &'a limit::Record,
}

pub(super) fn acceptable(path: &str, vault_epoch: u64) -> bool {
    let filter = EphemeralSecretFilter::new(vault_epoch, vec![]);
    path.len() <= 1024
        && (path == "."
            || path
                .split('/')
                .all(|part| safe(part, &filter) && !part.starts_with('.')))
}

impl Observation<'_> {
    pub(super) fn capture(&self, path: &str, offset: usize) -> Result<Image> {
        let Self {
            generation,
            target,
            grant,
            lineage,
            vault_epoch,
            caller,
            policy,
        } = *self;
        let filter = EphemeralSecretFilter::new(vault_epoch, vec![]);
        if !acceptable(path, vault_epoch) {
            return Err(denied());
        }
        policy.path(path)?;
        let root = ScopedRoot::new_exact_unix(&target.root).map_err(|_| denied())?;
        let snapshot = root
            .directory_snapshot_exact_unix(
                path,
                |leaf| safe(leaf, &filter),
                Instant::now() + Duration::from_millis(750),
            )
            .ok_or_else(denied)?;
        policy.inventory(&snapshot.revision, snapshot.entries.len())?;
        let review = hex::encode(Sha256::digest(
            json!([
                "taomni.fs.list.v1",
                generation,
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
        let review = policy.cursor(review);
        if offset != 0 && offset >= snapshot.entries.len() {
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
        let view = json!({
            "action":LIST,"runId":target.run,"taskId":target.task,"dispatchId":target.dispatch,
            "path":path,"review":review,"offset":offset,"nextOffset":next,"entries":rows,
        });
        Ok(Image {
            view,
            revision: snapshot.revision,
        })
    }
}

// Share the descriptor walk and original name filter, never a listing grant.
#[cfg(target_os = "linux")]
pub(in crate::orchestration) fn selected_image(
    root: &std::path::Path,
    path: &str,
    vault_epoch: u64,
) -> Result<([u8; 32], Vec<(String, bool)>)> {
    if !acceptable(path, vault_epoch) {
        return Err(denied());
    }
    let filter = EphemeralSecretFilter::new(vault_epoch, vec![]);
    let deadline = Instant::now() + Duration::from_millis(750);
    let snapshot = ScopedRoot::new_exact_unix(root)
        .map_err(|_| denied())?
        .directory_snapshot_exact_unix(path, |name| safe(name, &filter), deadline)
        .ok_or_else(denied)?;
    let rows = snapshot
        .entries
        .into_iter()
        .map(|entry| (entry.name, entry.directory))
        .collect();
    Ok((snapshot.revision, rows))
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
    if args["action"] != LIST || !acceptable(path, vault_epoch) {
        return Err(denied());
    }
    let (target, grant) = unix::target(store, caller, args, now, vault_epoch)?;
    let policy = limit::Record::load(store, &target, now)?;
    unix::authorize(store, &target, &grant, path, vault_epoch, now)?;
    let lineage = grant_lineage::dispatch_binding(store, &target.run, &target.dispatch, now)?;
    let view = Observation {
        generation: store.generation(),
        target: &target,
        grant: &grant,
        lineage: &lineage,
        caller,
        vault_epoch,
        policy: &policy,
    }
    .capture(path, offset)?
    .view;
    if offset != 0 && args["review"] != view["review"] {
        return Err(changed());
    }
    let fresh = store.authorization_now(now);
    let (current, current_grant) = unix::target(store, caller, args, fresh, vault_epoch)?;
    if policy != limit::Record::load(store, &current, fresh)?
        || target != current
        || grant != current_grant
        || lineage
            != grant_lineage::dispatch_binding(store, &current.run, &current.dispatch, fresh)?
    {
        return Err(changed());
    }
    unix::authorize(store, &current, &current_grant, path, vault_epoch, fresh)?;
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
