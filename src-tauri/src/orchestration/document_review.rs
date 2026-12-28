//! Explicit worker proposal. Core binds the original file and parent to the
//! approval without storing the proposed body in snapshots or audit events.
use super::*;
use crate::orchestration::contract::AuthenticatedPrincipal;

pub(crate) fn bind_edit(args: &mut Value, binding: &str) -> Result<String> {
    if args["reviewDocument"] != true
        || args.as_object().is_none_or(|obj| {
            obj.keys().any(|key| {
                !matches!(
                    key.as_str(),
                    "action"
                        | "path"
                        | "worktreeRoot"
                        | "reviewDocument"
                        | "content"
                        | "expectedSha256"
                )
            })
        })
    {
        return Err(stale());
    }
    let path = args["path"].as_str().ok_or_else(stale)?;
    let root = Path::new(args["worktreeRoot"].as_str().ok_or_else(stale)?);
    let content = args["content"].as_str().ok_or_else(stale)?;
    if path.len() > 1024
        || path.chars().any(char::is_control)
        || content.len() > 512 * 1024
        || content.contains('\0')
    {
        return Err(stale());
    }
    let tree = ScopedRoot::new_exact_unix(root).map_err(|_| stale())?;
    let (parent, leaf) = tree.pin_parent_exact_unix(path).map_err(|_| stale())?;
    let expected = args["expectedSha256"].as_str().ok_or_else(stale)?;
    let current = if expected == "ABSENT" {
        if !parent.absent_leaf_exact_unix(&leaf).unwrap_or(false) {
            return Err(stale());
        }
        None
    } else {
        let file = identity(&parent, &leaf)?;
        if expected != file.digest {
            return Err(stale());
        }
        Some(file)
    };
    let mut dirs = Vec::new();
    for dir in [&tree, &parent] {
        let meta = dir.path.symlink_metadata().map_err(|_| stale())?;
        if !dir.is_current_exact_unix().unwrap_or(false) {
            return Err(stale());
        }
        dirs.push((meta.dev(), meta.ino()));
    }
    let next = hex::encode(Sha256::digest(content.as_bytes()));
    let operation = if current.is_some() {
        "Replace"
    } else {
        "Create"
    };
    let summary = format!(
        "{operation} {path} · {} UTF-8 bytes · SHA-256 {expected} → {next}",
        content.len()
    );
    args["editBinding"] = json!(hex::encode(Sha256::digest(
        json!([binding, dirs, current]).to_string()
    )));
    Ok(summary)
}

pub(crate) fn request(
    store: &mut OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    args: &Value,
    scope: &str,
    summary: String,
    now: i64,
    grant_expires: i64,
) -> Result<Value> {
    let actor = crate::orchestration::authority::resolve_bound_caller(store, principal)?;
    let path = args["path"].as_str().ok_or_else(stale)?;
    let action = args["action"].as_str().ok_or_else(stale)?;
    let expiry = grant_expires.min(now.saturating_add(60_000));
    if expiry <= now || path.len() > 1024 || path.chars().any(char::is_control) {
        return Err(stale());
    }
    let pending:i64 = store.conn.query_row(
        "SELECT COUNT(*) FROM approvals WHERE dispatch_id=?1 AND command=?2 AND state='open' AND expires_at>?3",
        params![actor.dispatch_id,action,now],|r|r.get(0)).map_err(|_|stale())?;
    if pending >= 4 {
        return Err(stale());
    }
    let branch: String = store
        .conn
        .query_row(
            "SELECT branch FROM tasks WHERE run_id=?1 AND id=?2 AND active_dispatch_id=?3",
            params![actor.run_id, actor.task_id, actor.dispatch_id],
            |r| r.get(0),
        )
        .map_err(|_| stale())?;
    let plan = crate::orchestration::approval::OperationPlan {
        run_id: actor.run_id,
        task_id: actor.task_id,
        dispatch_id: actor.dispatch_id,
        command: action.into(),
        target_id: path.into(),
        canonical_args: args.clone(),
        person_only: true,
        owner_label: "main".into(),
        expires_at_ms: Some(expiry),
        preview: json!({"scope":scope,"target":path,"branch":branch,
            "summary":summary}),
    };
    let (approval, hash, _) = store.create_approval(&plan, now)?;
    Ok(
        json!({"state":"approval_required","approvalId":approval,"previewHash":hash,"expiresAtMs":expiry}),
    )
}

#[test]
fn r77_document_plan_needs_explicit_main_approval_without_write_access() {
    use crate::orchestration::{
        contract::{ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest},
        service::OrchestrationService,
        store::now_ms,
    };
    let svc = OrchestrationService::open_in_memory("document-plan").unwrap();
    let send = |window: &str, command: &str, params: Value| {
        svc.execute(
            &AuthenticatedPrincipal::desktop_human(window, now_ms()),
            OrchestrationRequest {
                protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                command: command.into(),
                request_id: Uuid::new_v4().to_string(),
                params,
            },
        )
    };
    let input = json!({"projectId":"fixture","baseRef":"main","objective":"Propose edit","leadAgent":"Codex",
        "requestedScope":["worktree:read","document.edit"]});
    assert!(!send("other", "run.plan", input.clone()).ok);
    let run = send("main", "run.plan", input).result.unwrap()["runId"].clone();
    assert!(!send("main", "run.approve", json!({"runId":run})).ok);
    let mut approval = json!({"runId":run,"approvedScope":["worktree:read","document.edit"]});
    assert!(!send("other", "run.approve", approval.clone()).ok);
    approval["approvedScope"] = json!(["worktree:read", "worktree:write", "document.edit"]);
    assert!(!send("main", "run.approve", approval.clone()).ok);
    approval["approvedScope"] = json!(["worktree:read", "document.edit"]);
    assert!(send("main", "run.approve", approval).ok);
    svc.commit(|s| {
        let claim = s.claim_next(now_ms())?.unwrap();
        let raw: String = s
            .conn
            .query_row(
                "SELECT actions_json FROM grants WHERE dispatch_id=?1",
                [claim.dispatch_id],
                |r| r.get(0),
            )
            .unwrap();
        let actions: Vec<String> = serde_json::from_str(&raw).unwrap();
        assert!(actions.iter().any(|a| a == "document.edit"));
        assert!(
            !actions
                .iter()
                .any(|a| matches!(a.as_str(), "worktree:write" | "notes.write"))
        );
        Ok(())
    })
    .unwrap();
}
