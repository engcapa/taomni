//! Explicitly granted local DOCX body projection from one live Core worktree.
use super::contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError, PrincipalRole};
use super::domain_auth::{
    authorize_domain_action, is_desktop_human, resolve_caller_grant_and_root,
};
use super::policy::{GrantScope, SensitivityLabel};
use super::scheduler::{store_err, store_msg_err};
use super::store::OrchestrationStore;
use rusqlite::params;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub(super) const ACTION: &str = "viewer.read_docx";
fn denied() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::ScopeDenied, false, "orch.error.worktreeNotBound")
}
fn changed() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::Conflict,
        true,
        "orch.error.fileIdentityUnverified",
    )
}
#[derive(Debug, Clone, PartialEq, Eq)]
struct Target {
    run: String,
    task: String,
    dispatch: String,
    epoch: i64,
    root: PathBuf,
}

/// For a desktop human the selected attempt is separately checked; the actual
/// actor remains the human. The verifier is only a dispatch-grant lookup key.
fn target(
    store: &OrchestrationStore,
    caller: &AuthenticatedPrincipal,
    args: &Value,
    now: i64,
    vault_epoch: u64,
) -> Result<(Target, GrantScope), OrchestrationError> {
    if args.as_object().is_none_or(|object| {
        object.keys().any(|key| {
            !matches!(
                key.as_str(),
                "action" | "path" | "runId" | "taskId" | "dispatchId"
            )
        })
    }) {
        return Err(denied());
    }
    let value = |key: &str| args.get(key).and_then(Value::as_str);
    let (run, task, dispatch) = if is_desktop_human(caller) {
        if caller.channel != "desktop:main" {
            return Err(denied());
        }
        (
            value("runId").ok_or_else(denied)?.to_owned(),
            value("taskId").ok_or_else(denied)?.to_owned(),
            value("dispatchId").ok_or_else(denied)?.to_owned(),
        )
    } else {
        let bound = super::authority::resolve_bound_caller(store, caller)?;
        for (key, actual) in [
            ("runId", &bound.run_id),
            ("taskId", &bound.task_id),
            ("dispatchId", &bound.dispatch_id),
        ] {
            if args.get(key).is_some() && value(key) != Some(actual.as_str()) {
                return Err(denied());
            }
        }
        (bound.run_id, bound.task_id, bound.dispatch_id)
    };
    let rows = store.conn.prepare(
        "SELECT d.epoch,w.worktree_path FROM dispatches d
         JOIN tasks t ON t.id=d.task_id AND t.active_dispatch_id=d.id
         JOIN runs r ON r.id=t.run_id JOIN worktrees w ON w.owner_dispatch_id=d.id AND w.task_id=t.id AND w.run_id=r.id
         WHERE r.id=?1 AND t.id=?2 AND d.id=?3 AND r.state='active' AND d.state='active'
           AND d.fenced_at IS NULL AND w.quarantined=0"
    ).and_then(|mut statement| {
        statement.query_map(params![run,task,dispatch], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()
    }).map_err(|e| store_err("lookup owned document worktree", e))?;
    let [(epoch, root)] = rows.as_slice() else {
        return Err(denied());
    };
    let verifier = if is_desktop_human(caller) {
        AuthenticatedPrincipal {
            subject: caller.subject.clone(),
            role: PrincipalRole::Worker,
            channel: caller.channel.clone(),
            device_id: None,
            run_id: Some(run.clone()),
            dispatch_id: Some(dispatch.clone()),
            epoch: Some(u64::try_from(*epoch).map_err(|_| denied())?),
            audience: caller.audience.clone(),
            authenticated_at_ms: caller.authenticated_at_ms,
        }
    } else {
        caller.clone()
    };
    super::grant_lineage::dispatch_binding(store, &run, &dispatch, now)?;
    let (grant, effective_root) =
        resolve_caller_grant_and_root(store, &verifier, ACTION, None, vault_epoch, false, now)?;
    if effective_root.as_deref() != Some(root.as_str()) {
        return Err(denied());
    }
    Ok((
        Target {
            run,
            task,
            dispatch,
            epoch: *epoch,
            root: PathBuf::from(root),
        },
        grant,
    ))
}

fn relative(args: &Value) -> Result<&str, OrchestrationError> {
    let path = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(denied)?;
    if path.is_empty()
        || path.len() > 1024
        || path.contains(['\\', ':', '\0'])
        || path.chars().any(char::is_control)
        || path
            .split('/')
            .any(|p| p.is_empty() || p.starts_with('.') || p.ends_with([' ', '.']))
        || !Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("docx"))
    {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.docxPathDenied",
        ));
    }
    Ok(path)
}

fn authorize(
    store: &OrchestrationStore,
    target: &Target,
    grant: &GrantScope,
    relative: &str,
    vault_epoch: u64,
    now: i64,
) -> Result<(), OrchestrationError> {
    let path = target.root.join(relative);
    authorize_domain_action(
        store,
        grant,
        ACTION,
        &[SensitivityLabel::Internal],
        "local:workspace",
        Some(&path),
        vault_epoch,
        now,
    )?;
    authorize_domain_action(
        store,
        grant,
        "worktree:read",
        &[SensitivityLabel::Public],
        "local",
        Some(&path),
        vault_epoch,
        now,
    )
}

/// Revalidate the selected attempt as the result is released, including a
/// desktop human whose own principal is intentionally not dispatch-bound.
pub(super) fn verify_release(
    store: &OrchestrationStore,
    caller: &AuthenticatedPrincipal,
    args: &Value,
    result: &Value,
    vault_epoch: u64,
    now: i64,
) -> Result<(), OrchestrationError> {
    let now = store.authorization_now(now);
    let relative = relative(args)?;
    let (selected, grant) = target(store, caller, args, now, vault_epoch)?;
    authorize(store, &selected, &grant, relative, vault_epoch, now)?;
    if result["action"] != ACTION
        || result["runId"] != selected.run
        || result["taskId"] != selected.task
        || result["dispatchId"] != selected.dispatch
        || result["path"] != relative
    {
        return Err(changed());
    }
    Ok(())
}

#[cfg(not(unix))]
pub(super) fn read(
    _: &mut OrchestrationStore,
    _: &AuthenticatedPrincipal,
    _: &Value,
    _: u64,
    _: i64,
) -> Result<Value, OrchestrationError> {
    Err(OrchestrationError::new(
        ErrorCode::ToolUnavailable,
        false,
        "orch.error.docxUnsupported",
    ))
}

#[cfg(unix)]
pub(super) fn read(
    store: &mut OrchestrationStore,
    caller: &AuthenticatedPrincipal,
    args: &Value,
    vault_epoch: u64,
    now: i64,
) -> Result<Value, OrchestrationError> {
    let now = store.authorization_now(now);
    let relative = relative(args)?;
    let (selected, grant) = target(store, caller, args, now, vault_epoch)?;
    authorize(store, &selected, &grant, relative, vault_epoch, now)?;
    let scope = crate::viewer::ScopedRoot::new_exact_unix(&selected.root).map_err(|_| denied())?;
    let mut file = scope.open(relative).map_err(|_| denied())?;
    let initial = file.metadata().map_err(|_| changed())?;
    let identity = super::local_document::file_identity(&file)?;
    if initial.len() > super::docx_projection::MAX_DOCX_BYTES {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.outputTooLarge",
        ));
    }
    let bytes = crate::viewer::bounded_read(&mut file, super::docx_projection::MAX_DOCX_BYTES)
        .map_err(|_| changed())?;
    if bytes.len() as u64 != initial.len() {
        return Err(changed());
    }
    // Stable opened source and fresh named source must agree, before and after
    // parsing. No XML part is loaded from a path or external relationship.
    verify_file(&scope, relative, &file, &initial, &identity)?;
    let source_sha = hex::encode(Sha256::digest(&bytes));
    let parsed = super::docx_projection::project(bytes)?;
    verify_file(&scope, relative, &file, &initial, &identity)?;
    let now = store.authorization_now(now);
    let (fresh, fresh_grant) = target(store, caller, args, now, vault_epoch)?;
    if fresh != selected || fresh_grant != grant {
        return Err(changed());
    }
    authorize(store, &fresh, &fresh_grant, relative, vault_epoch, now)?;
    let mut filter = super::executor::EphemeralSecretFilter::new(vault_epoch, vec![]);
    filter.inspect_chunk(relative)?;
    filter.inspect_chunk(&parsed.content)?;
    let result = json!({ "action":ACTION,"runId":selected.run,"taskId":selected.task,"dispatchId":selected.dispatch,
        "path":relative,"projection":"docx-direct-body-paragraph-text-v1","content":parsed.content,"sourceSha256":source_sha,
        "sourceBytes":initial.len(),"paragraphs":parsed.paragraphs,"omittedParagraphs":parsed.omitted_paragraphs,"omittedBodyBlocks":parsed.omitted_body_blocks });
    if result.to_string().len() > 256 * 1024 {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.outputTooLarge",
        ));
    }
    // Recheck the named source and current grant after text filtering and
    // bounded serialization, directly before the audited disclosure.
    verify_file(&scope, relative, &file, &initial, &identity)?;
    let now = store.authorization_now(now);
    let (last, last_grant) = target(store, caller, args, now, vault_epoch)?;
    if last != selected || last_grant != grant {
        return Err(changed());
    }
    authorize(store, &last, &last_grant, relative, vault_epoch, now)?;
    store.append_event(Some(&selected.run), &selected.dispatch, selected.epoch, "viewer.docx_read",
        &json!({"taskId":selected.task,"dispatchId":selected.dispatch,"actor":caller.subject,"sourceBytes":initial.len(),"paragraphs":parsed.paragraphs}), now)
        .map_err(|e| store_msg_err(&e))?;
    Ok(result)
}

#[cfg(unix)]
fn verify_file(
    scope: &crate::viewer::ScopedRoot,
    relative: &str,
    file: &std::fs::File,
    initial: &std::fs::Metadata,
    identity: &str,
) -> Result<(), OrchestrationError> {
    use std::os::unix::fs::MetadataExt;
    let now = |m: &std::fs::Metadata| {
        (
            m.len(),
            m.mtime(),
            m.mtime_nsec(),
            m.ctime(),
            m.ctime_nsec(),
        )
    };
    let fresh = scope.open(relative).map_err(|_| changed())?;
    if !scope.is_current_exact_unix().map_err(|_| changed())?
        || super::local_document::file_identity(file)? != identity
        || super::local_document::file_identity(&fresh)? != identity
        || now(&file.metadata().map_err(|_| changed())?) != now(initial)
        || now(&fresh.metadata().map_err(|_| changed())?) != now(initial)
    {
        return Err(changed());
    }
    Ok(())
}

#[cfg(all(test, unix))]
#[path = "docx_read_tests.rs"]
mod tests;
