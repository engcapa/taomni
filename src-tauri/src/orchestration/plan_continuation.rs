//! Restored runs never regain grants. A main-window owner can draft a new
//! independent plan with a recorded origin and separate execution approval.
use super::contract::CreateRunParams;
use super::{
    contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest},
    dispatch_cmd::parse_params,
    scheduler::store_err,
    store::OrchestrationStore,
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Origin {
    pub run_id: String,
    created_at_ms: i64,
    generation: String,
}

pub(super) fn validate(
    store: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
) -> Result<Option<Origin>, OrchestrationError> {
    let Some(source) = req.params.get("continuationOf") else {
        return Ok(None);
    };
    let origin: Origin = parse_params(source)?;
    let denied = || {
        OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.invalidContinuation",
        )
    };
    if req.command != "run.plan"
        || !super::domain_auth::is_desktop_human(principal)
        || principal.channel != "desktop:main"
        || principal.audience != "taomni.orchestration.desktop"
        || origin.generation != store.generation()
        || origin.run_id.is_empty()
        || !req.params["requestedScope"]
            .as_array()
            .is_some_and(|scope| scope.iter().any(|s| s == "worktree:read"))
        || req.params["leadAgent"].as_str().is_none_or(|s| {
            !matches!(
                s,
                "Claude Code" | "Codex" | "ACP · Gemini" | "acp-v2" | "Taomni Built-in"
            )
        })
    {
        return Err(denied());
    }
    let owned:bool=store.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM runs WHERE id=?1 AND state='frozen' AND coordinator_principal=?2 AND created_at=?3)",
        params![origin.run_id,principal.subject,origin.created_at_ms], |r|r.get(0)
    ).map_err(|e|store_err("verify frozen plan owner",e))?;
    if !owned {
        return Err(denied());
    }
    let pending = store
        .conn
        .prepare(
            "SELECT d.id,d.state FROM dispatches d JOIN tasks t ON d.task_id=t.id
         WHERE t.run_id=?1 AND (d.state!='settled' OR d.slot_held!=0 OR d.settled_at IS NULL)",
        )
        .and_then(|mut q| {
            q.query_map([&origin.run_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()
        })
        .map_err(|e| store_err("verify prior dispatch exit", e))?;
    for (id, state) in pending {
        if state != "fenced" || !store.has_fenced_exit_proof(&id)? {
            return Err(OrchestrationError::new(
                ErrorCode::Conflict,
                false,
                "orch.error.budgetActorRecoveryRequired",
            ));
        }
    }
    Ok(Some(origin))
}

pub(super) fn create(
    store: &mut OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    now: i64,
    pin: Option<Result<(String, String), OrchestrationError>>,
    origin: Option<Origin>,
) -> Result<(u64, Value, Option<&'static str>, String), OrchestrationError> {
    let mut raw = req.params.clone();
    let delegation = super::delegate_plan::Budget::extract(&mut raw, principal, origin.is_some())?;
    if let Some(params) = raw.as_object_mut() {
        params.remove("continuationOf");
        let lead = params
            .get("leadAgent")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        match (
            super::pty_catalog::requested(&lead),
            params.remove("ptyPeerRef"),
        ) {
            (false, None) => {}
            (true, Some(pin)) if pin == super::pty_catalog::target(&lead)?.binding() => {}
            _ => return Err(super::pty_catalog::denied()),
        }
        if super::acp_peer::requested(&lead)
            && (!params.contains_key("acpPeerRef")
                || !super::domain_auth::is_desktop_human(principal)
                || principal.channel != "desktop:main")
        {
            return Err(OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.invalidApprovedScope",
            ));
        }
        if let Some(expected) = params.remove("acpPeerRef") {
            if !params
                .get("leadAgent")
                .and_then(Value::as_str)
                .is_some_and(super::acp_peer::requested)
                || expected != super::acp_peer::Pin::configured()?.binding()
            {
                return Err(OrchestrationError::new(
                    ErrorCode::PreviewStale,
                    false,
                    "orch.error.previewStale",
                ));
            }
        }
    }
    let ceiling = raw
        .as_object_mut()
        .and_then(|obj| obj.remove("requestedScope"))
        .map(|v| parse_params::<Vec<String>>(&v))
        .transpose()?;
    let input: CreateRunParams = parse_params(&raw)?;
    let optional_scope: Vec<String> = ceiling
        .iter()
        .flatten()
        .filter(|s| super::plans::is_optional_plan_scope(s))
        .cloned()
        .collect();
    let owner_model = crate::orchestration::provider_label::owner_provider(&input.lead_agent)
        .is_some()
        && optional_scope.iter().any(|v| v == "model.request");
    if (owner_model || optional_scope.iter().any(|v| v == "git.list_branches"))
        && (origin.is_some()
            || principal.audience != "taomni.orchestration.desktop"
            || principal.device_id.as_deref() != Some("local-desktop"))
    {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.invalidApprovedScope",
        ));
    }
    if origin.is_some()
        && optional_scope
            .iter()
            .any(|s| super::worker_sessions::restricted_action(s))
    {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.invalidApprovedScope",
        ));
    }
    if !optional_scope.is_empty()
        && (!super::domain_auth::is_desktop_human(principal) || principal.channel != "desktop:main")
    {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.invalidApprovedScope",
        ));
    }
    let (run_id, task_id, seq) =
        store.create_scoped_plan(&principal.subject, &input, &optional_scope, now)?;
    if let Some(scope) = ceiling {
        store.narrow_plan_scope(&run_id, &scope)?;
    }
    #[cfg(unix)]
    if optional_scope.iter().any(|s| s == "git.list_branches") {
        super::git_branch_read::listing::pin_plan(
            store,
            &principal.subject,
            &input,
            &optional_scope,
            &run_id,
            &task_id,
        )?;
    }
    if let Some(budget) = delegation {
        budget.stage(store, &run_id, &task_id, now)?;
    }
    if input.lead_agent == "Taomni Built-in" {
        let (root, oid) = pin.ok_or_else(|| {
            OrchestrationError::new(ErrorCode::Unauthorized, false, "orch.error.roleDenied")
        })??;
        store
            .conn
            .execute(
                "INSERT INTO inspection_pins(run_id,repo_root,base_commit) VALUES (?1,?2,?3)",
                rusqlite::params![run_id, root, oid],
            )
            .map_err(|e| super::scheduler::store_err("pin inspection", e))?;
    }
    let mut result = json!({"runId":run_id,"taskId":task_id});
    let seq = if let Some(origin) = origin {
        result["continuedFrom"] = json!(origin.run_id);
        store
            .append_event(
                Some(&run_id),
                &run_id,
                1,
                "run.continuation_planned",
                &result,
                now,
            )
            .map_err(|e| super::scheduler::store_msg_err(&e))?
    } else {
        seq
    };
    Ok((seq, result, None, run_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::{
        contract::{CreateRunParams, ORCHESTRATION_PROTOCOL_V1},
        service::OrchestrationService,
        store::now_ms,
    };
    use serde_json::json;
    #[test]
    fn r56_restored_plan_gets_new_identity_and_waits_for_fresh_approval() {
        let temp = tempfile::tempdir().unwrap();
        let main = AuthenticatedPrincipal::desktop_human("main", now_ms());
        let input = CreateRunParams {
            project_id: "old-project".into(),
            base_ref: "main".into(),
            objective: "old objective".into(),
            lead_agent: "Codex".into(),
            policy_ref: None,
        };
        let origin = {
            let svc = OrchestrationService::open_persistent(temp.path(), "before").unwrap();
            svc.commit(|s| s.create_run(&main.subject, &input, 100))
                .unwrap()
                .0
        };
        let svc = OrchestrationService::open_persistent(temp.path(), "after").unwrap();
        let mut proposal = json!({"continuationOf":{"runId":origin,"createdAtMs":100,"generation":"before"},
            "requestedScope":["worktree:read"],"objective":"new objective","baseRef":"branch",
            "projectId":"new-project","leadAgent":"Codex"});
        let send = |actor: &AuthenticatedPrincipal, id: &str, p: &serde_json::Value| {
            svc.execute(
                actor,
                OrchestrationRequest {
                    protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                    command: "run.plan".into(),
                    request_id: id.into(),
                    params: p.clone(),
                },
            )
        };
        assert!(!send(&main, "old", &proposal).ok);
        proposal["continuationOf"]["generation"] = json!("after");
        assert!(
            !send(
                &AuthenticatedPrincipal::desktop_human("detached", now_ms()),
                "other",
                &proposal
            )
            .ok
        );
        svc.with_store(|s| {
            s.conn.execute("INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
                VALUES('prior',?1,'title','Codex','main','{}','[]','failed',1,1)",[&origin]).unwrap();
            s.conn.execute("INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,state,created_at)
                VALUES('old','prior',1,'Codex','env','wt','grant','fenced',1)",[]).unwrap();
            Ok(())
        }).unwrap();
        assert!(!send(&main, "blocked", &proposal).ok);
        svc.with_store(|s| {
            s.conn
                .execute(
                    "UPDATE dispatches SET state='settled',settled_at=50 WHERE id='old'",
                    [],
                )
                .unwrap();
            Ok(())
        })
        .unwrap();
        let result = send(&main, "new", &proposal);
        assert!(result.ok, "{result:?}");
        let value = result.result.unwrap();
        assert_eq!(value["continuedFrom"], origin);
        assert_ne!(value["runId"], origin);
        assert_eq!(send(&main, "new", &proposal).result.unwrap(), value);
        svc.with_store(|s|{
            let old:String=s.conn.query_row("SELECT state FROM runs WHERE id=?1",[&origin],|r|r.get(0)).unwrap();
            assert_eq!(old,"frozen");
            assert_eq!(s.conn.query_row("SELECT COUNT(*) FROM tasks WHERE run_id=?1 AND json_extract(spec_json,'$.planOnly')=1 AND json_extract(spec_json,'$.objective')='new objective'",
                [value["runId"].as_str().unwrap()],|r|r.get::<_,i64>(0)).unwrap(),3);
            assert!(s.claim_next(now_ms()).unwrap().is_none());
            assert_eq!(s.conn.query_row("SELECT COUNT(*) FROM events WHERE event_type='run.continuation_planned'",[],|r|r.get::<_,i64>(0)).unwrap(),1);
            Ok(())
        }).unwrap();
    }
}
