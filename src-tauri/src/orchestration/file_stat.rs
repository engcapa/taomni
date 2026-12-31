//! Scope resolution for worktree metadata. A stat grant still authorizes
//! just one named file. Listing safe child names needs a separate grant.
//! Neither operation opens file contents or follows symbolic links.
use super::contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError};
use super::store::OrchestrationStore;
use serde_json::Value;

pub(super) const ACTION: &str = "fs.stat";
pub(super) const LIST: &str = "fs.list";

#[cfg(unix)]
#[path = "file_list_limit/mod.rs"]
pub(crate) mod limit;
#[cfg(unix)]
#[path = "file_list.rs"]
mod listing;
#[cfg(target_os = "linux")]
pub(super) use listing::selected_image;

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
        "orch.error.fileStatUnsupported",
    ))
}

#[cfg(not(unix))]
pub(super) fn verify_release(
    _: &OrchestrationStore,
    _: &AuthenticatedPrincipal,
    _: &Value,
    _: &Value,
    _: u64,
    _: i64,
) -> Result<(), OrchestrationError> {
    Err(OrchestrationError::new(
        ErrorCode::ToolUnavailable,
        false,
        "orch.error.fileStatUnsupported",
    ))
}

#[cfg(unix)]
mod unix {
    use super::*;
    use crate::orchestration::{
        authority::resolve_bound_caller,
        contract::PrincipalRole,
        domain_auth::{authorize_domain_action, is_desktop_human, resolve_caller_grant_and_root},
        policy::{GrantScope, SensitivityLabel},
        scheduler::{store_err, store_msg_err},
    };
    use crate::viewer::paths::{ScopedRegularFileStat, ScopedRoot};
    use rusqlite::params;
    use serde_json::json;
    use std::path::PathBuf;

    fn denied() -> OrchestrationError {
        OrchestrationError::new(ErrorCode::ScopeDenied, false, "orch.error.fileStatDenied")
    }

    fn changed() -> OrchestrationError {
        OrchestrationError::new(ErrorCode::Conflict, true, "orch.error.fileStatChanged")
    }

    #[derive(Debug, PartialEq, Eq)]
    pub(super) struct Target {
        pub(super) run: String,
        pub(super) task: String,
        pub(super) dispatch: String,
        pub(super) epoch: i64,
        pub(super) root: PathBuf,
        action: &'static str,
    }

    pub(super) fn target(
        store: &OrchestrationStore,
        caller: &AuthenticatedPrincipal,
        args: &Value,
        now: i64,
        vault_epoch: u64,
    ) -> Result<(Target, GrantScope), OrchestrationError> {
        let action = match args["action"].as_str() {
            Some(ACTION) => ACTION,
            Some(LIST) => LIST,
            _ => return Err(denied()),
        };
        if args.as_object().is_none_or(|object| {
            object.keys().any(|key| {
                !matches!(
                    key.as_str(),
                    "action" | "path" | "runId" | "taskId" | "dispatchId"
                ) && !(action == LIST && matches!(key.as_str(), "offset" | "review"))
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
            let bound = resolve_bound_caller(store, caller)?;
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
        let rows = store
            .conn
            .prepare(
                "SELECT d.epoch,w.worktree_path FROM dispatches d
             JOIN tasks t ON t.id=d.task_id AND t.active_dispatch_id=d.id
             JOIN runs r ON r.id=t.run_id JOIN worktrees w ON w.owner_dispatch_id=d.id
                  AND w.task_id=t.id AND w.run_id=r.id
             WHERE r.id=?1 AND t.id=?2 AND d.id=?3 AND r.state='active' AND d.state='active'
               AND d.fenced_at IS NULL AND w.quarantined=0",
            )
            .and_then(|mut statement| {
                statement
                    .query_map(params![run, task, dispatch], |row| {
                        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .map_err(|e| store_err("lookup bound file metadata target", e))?;
        let [(epoch, root)] = rows.as_slice() else {
            return Err(denied());
        };
        // Desktop main observes only this attempt's active, explicitly granted
        // file scope. The synthetic verifier is a lookup key, not the audit actor.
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
        let (grant, effective_root) =
            resolve_caller_grant_and_root(store, &verifier, action, None, vault_epoch, false, now)?;
        if effective_root.as_deref() != Some(root.as_str()) {
            return Err(denied());
        }
        Ok((
            Target {
                action,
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
                .any(|part| part.is_empty() || part.starts_with('.') || part.ends_with([' ', '.']))
        {
            return Err(denied());
        }
        Ok(path)
    }

    pub(super) fn authorize(
        store: &OrchestrationStore,
        selected: &Target,
        grant: &GrantScope,
        relative: &str,
        vault_epoch: u64,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        let path = selected.root.join(relative);
        authorize_domain_action(
            store,
            grant,
            selected.action,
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

    pub(super) fn verify_named(
        root: &ScopedRoot,
        parent: &ScopedRoot,
        leaf: &str,
        initial: &ScopedRegularFileStat,
    ) -> Result<(), OrchestrationError> {
        if !root.is_current_exact_unix().map_err(|_| changed())?
            || !root
                .stat_contains_device_exact_unix(initial)
                .map_err(|_| changed())?
            || !parent.is_current_exact_unix().map_err(|_| changed())?
            || &parent
                .stat_regular_leaf_exact_unix(leaf)
                .map_err(|_| changed())?
                != initial
        {
            return Err(changed());
        }
        Ok(())
    }

    /// Read responses can outlive the first writer lock. Before disclosure,
    /// revalidate the actual attempt/Grant even for a non-dispatch desktop actor.
    pub(crate) fn verify_release(
        store: &OrchestrationStore,
        caller: &AuthenticatedPrincipal,
        args: &Value,
        result: &Value,
        vault_epoch: u64,
        now: i64,
    ) -> Result<(), OrchestrationError> {
        if args["action"] == LIST {
            return listing::verify_release(store, caller, args, result, vault_epoch, now);
        }
        let now = store.authorization_now(now);
        let relative = relative(args)?;
        let (selected, grant) = target(store, caller, args, now, vault_epoch)?;
        authorize(store, &selected, &grant, relative, vault_epoch, now)?;
        if result["action"] != ACTION
            || result["kind"] != "regular-file"
            || result["runId"] != selected.run
            || result["taskId"] != selected.task
            || result["dispatchId"] != selected.dispatch
        {
            return Err(changed());
        }
        Ok(())
    }

    pub(crate) fn read(
        store: &mut OrchestrationStore,
        caller: &AuthenticatedPrincipal,
        args: &Value,
        vault_epoch: u64,
        now: i64,
    ) -> Result<Value, OrchestrationError> {
        if args["action"] == LIST {
            return listing::read(store, caller, args, vault_epoch, now);
        }
        let now = store.authorization_now(now);
        let relative = relative(args)?;
        let (selected, grant) = target(store, caller, args, now, vault_epoch)?;
        authorize(store, &selected, &grant, relative, vault_epoch, now)?;
        // The user supplied path is only used below a pinned, exact root and
        // parent. fstatat(NO_FOLLOW) inspects the actual leaf without opening a
        // FIFO/device. Hidden components and linked/nonregular leaves are denied.
        let root = ScopedRoot::new_exact_unix(&selected.root).map_err(|_| denied())?;
        let (parent, leaf) = root.pin_parent_exact_unix(relative).map_err(|_| denied())?;
        let initial = parent
            .stat_regular_leaf_exact_unix(&leaf)
            .map_err(|_| denied())?;
        verify_named(&root, &parent, &leaf, &initial)?;
        let now = store.authorization_now(now);
        let (fresh, fresh_grant) = target(store, caller, args, now, vault_epoch)?;
        if fresh != selected || fresh_grant != grant {
            return Err(changed());
        }
        authorize(store, &fresh, &fresh_grant, relative, vault_epoch, now)?;
        // Do not echo paths, absolute host metadata, owner/group, inode/device,
        // or raw OS errors. Exact decimal bytes and Unix milliseconds avoid JS
        // number truncation; this is metadata, not a content integrity digest.
        let result = json!({
            "action":ACTION,"runId":selected.run,"taskId":selected.task,"dispatchId":selected.dispatch,
            "kind":"regular-file","sizeBytes":initial.size_bytes().to_string(),
            "modifiedAtUnixMs":initial.modified_at_unix_ms().to_string()
        });
        verify_named(&root, &parent, &leaf, &initial)?;
        let now = store.authorization_now(now);
        let (last, last_grant) = target(store, caller, args, now, vault_epoch)?;
        if last != selected || last_grant != grant {
            return Err(changed());
        }
        authorize(store, &last, &last_grant, relative, vault_epoch, now)?;
        // No path/metadata in globally observable events or idempotency receipt.
        store.append_event(Some(&selected.run),&selected.dispatch,selected.epoch,"fs.stat_read",
            &json!({"taskId":selected.task,"dispatchId":selected.dispatch,"actor":caller.subject}),now)
            .map_err(|e|store_msg_err(&e))?;
        Ok(result)
    }
}

#[cfg(unix)]
pub(super) use unix::{read, verify_release};

#[cfg(all(test, unix))]
#[path = "file_stat_tests.rs"]
mod tests;
