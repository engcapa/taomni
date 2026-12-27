//! The persisted automation trigger is an independent resource, not a child
//! of the Run that originally registered it. No credential references leave Core.
use super::{contract::OrchestrationError, scheduler::store_err, store::OrchestrationStore};
use serde_json::{Value, json};
impl OrchestrationStore {
    pub(super) fn list_owned_automation_triggers(
        &self,
        owner: &str,
    ) -> Result<Vec<Value>, OrchestrationError> {
        let mut stmt=self.conn.prepare("SELECT id,kind,project_id,timezone,schedule,config_json,enabled,blocked_reason FROM automation_triggers WHERE owner=?1 ORDER BY updated_at_ms DESC,id").map_err(|e|store_err("list automation triggers",e))?;
        let rows = stmt
            .query_map([owner], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, bool>(6)?,
                    r.get::<_, Option<String>>(7)?,
                ))
            })
            .map_err(|e| store_err("list automation trigger rows", e))?;
        rows.map(|row|{
            let (id,kind,project,timezone,schedule,raw,enabled,blocked)=row.map_err(|e|store_err("read automation trigger",e))?;
            let cfg:Value=serde_json::from_str(&raw).unwrap_or(Value::Null);
            let own=format!("trigger:{id}");
            let scope=if cfg.is_object(){match cfg.get("budgetScopeKey") {None=>Some(own.as_str()),Some(v)=>v.as_str().filter(|s|*s==own||s.starts_with("run:"))}}else{None};
            Ok(json!({"id":id,"kind":kind,"projectId":project,"timezone":timezone,"schedule":schedule,"objective":cfg["templateObjective"].as_str().unwrap_or_default(),"enabled":enabled,"budgetScopeKey":scope,"blockedReason":blocked,"credentialRequirementPending":!super::automation_rt::explicit_credentials_proven(&cfg)}))
        }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::{
        contract::{
            AuthenticatedPrincipal, CreateRunParams, ORCHESTRATION_PROTOCOL_V1,
            OrchestrationRequest,
        },
        service::OrchestrationService,
        store::now_ms,
    };
    #[test]
    fn r46_independent_trigger_survives_archival_and_remains_manageable() {
        let dir = tempfile::tempdir().unwrap();
        let principal = AuthenticatedPrincipal::desktop_human("main", now_ms());
        let svc = OrchestrationService::open_persistent(dir.path(), "trigger-management").unwrap();
        let run = svc
            .commit(|s| {
                s.create_run(
                    &principal.subject,
                    &CreateRunParams {
                        project_id: "repo".into(),
                        base_ref: "main".into(),
                        objective: "Recurring work".into(),
                        lead_agent: "Claude Code".into(),
                        policy_ref: None,
                    },
                    now_ms(),
                )
                .map(|v| v.0)
            })
            .unwrap();
        let id = format!("cron-{run}");
        let scope = format!("trigger:{id}");
        let send = |cmd: &str, key: &str, params: Value| {
            svc.execute(
                &principal,
                OrchestrationRequest {
                    protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                    request_id: key.into(),
                    command: cmd.into(),
                    params,
                },
            )
        };
        assert!(send("trigger.register","register",json!({"id":id,"kind":"cron","projectId":"repo","timezone":"UTC","schedule":"* * * * *","templateObjective":"Recurring work","leadAgent":"Claude Code","baseRef":"main","budgetScopeKey":scope,"estimatedTurnNano":"10","turnMode":"reserve"})).ok);
        assert!(
            send(
                "budget.set",
                "limit",
                json!({"scopeKey":scope,"limitNano":"100"})
            )
            .ok
        );
        assert!(send("run.archive", "archive", json!({"runId":run})).ok);
        let list = send("trigger.list", "list", json!({})).result.unwrap();
        assert_eq!(list["triggers"][0]["id"], id);
        assert_eq!(list["triggers"][0]["budgetScopeKey"], scope);
        assert_eq!(list["triggers"][0]["enabled"], true);
        assert!(
            send(
                "trigger.register",
                "pause",
                json!({"id":id,"enabled":false})
            )
            .ok
        );
        assert_eq!(
            send("trigger.list", "paused", json!({})).result.unwrap()["triggers"][0]["enabled"],
            false
        );
        assert!(
            send(
                "budget.set",
                "update-limit",
                json!({"scopeKey":scope,"limitNano":"200"})
            )
            .ok
        );
        assert!(
            send(
                "trigger.register",
                "resume",
                json!({"id":id,"enabled":true})
            )
            .ok
        );
        drop(svc);
        let reopened = OrchestrationService::open_persistent(dir.path(), "trigger-reopen").unwrap();
        reopened
            .with_store(|s| {
                assert!(
                    s.list_owned_automation_triggers("another-owner")
                        .unwrap()
                        .is_empty()
                );
                let list = s
                    .list_owned_automation_triggers(&principal.subject)
                    .unwrap();
                assert_eq!(list[0]["enabled"], true);
                assert_eq!(s.query_budget_status(&scope).unwrap().limit_nano, "200");
                Ok(())
            })
            .unwrap();
    }
}
