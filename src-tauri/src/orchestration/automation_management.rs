//! The persisted automation trigger is an independent resource, not a child
//! of the Run that originally registered it. No credential references leave Core.
use super::{
    contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError, PrincipalRole},
    scheduler::store_err,
    store::OrchestrationStore,
};
use serde_json::{Value, json};

#[path = "automation_receipts.rs"]
mod receipts;

impl OrchestrationStore {
    pub(super) fn automation_list(
        &self,
        principal: &AuthenticatedPrincipal,
        request: &Value,
        unlocked_main: bool,
        now: i64,
    ) -> Result<Value, OrchestrationError> {
        let denied =
            || OrchestrationError::new(ErrorCode::Unauthorized, false, "orch.error.roleDenied");
        if principal.role != PrincipalRole::Human || !principal.channel.starts_with("desktop:") {
            return Err(denied());
        }
        let private = unlocked_main && !self.conn.is_readonly("main").unwrap_or(true);
        if request.get("webhookReceipts").is_some() {
            if !private {
                return Err(denied());
            }
            return receipts::review(
                &self.conn,
                &principal.subject,
                self.generation(),
                request,
                self.authorization_now(now),
            )
            .ok_or_else(|| {
                OrchestrationError::new(ErrorCode::PreviewStale, false, "orch.error.previewStale")
            });
        }
        let triggers = self.list_owned_automation_triggers(&principal.subject)?;
        let mut result = json!({"triggers":triggers});
        // No counts in an ordinary list. The modal can explicitly ask about
        // availability; a later request must recheck the entire authority.
        if private && request == &json!({"webhookReview":true,"generation":self.generation()}) {
            result["webhookReview"] = json!({"generation":self.generation()});
        }
        Ok(result)
    }

    /// Legacy registration used to discard any declared credential key.
    /// Missing is therefore not evidence of no requirement. A main human
    /// must explicitly confirm no requirement or fully re-register an
    /// explicit requirement. Confirmation pauses the trigger; no auto-fire.
    pub(super) fn update_owned_automation_trigger(
        &mut self,
        owner: &str,
        id: &str,
        params: &Value,
        now: i64,
    ) -> Result<Option<Value>, OrchestrationError> {
        if let Some(confirm) = params.get("confirmNoCredentialRequired") {
            if confirm != &Value::Bool(true) || params.as_object().is_none_or(|o| o.len() != 2) {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidTrigger",
                ));
            }
            let changed = self.conn.execute(
                "UPDATE automation_triggers SET config_json=json_set(config_json,'$.requiredCredentialKey',json('null')), enabled=0, updated_at_ms=?3
                WHERE id=?1 AND owner=?2 AND json_valid(config_json) AND json_type(config_json)='object' AND json_type(config_json,'$.requiredCredentialKey') IS NULL",
                rusqlite::params![id,owner,now],
            ).map_err(|e|store_err("confirm legacy trigger credential intention",e))?;
            if changed != 1 {
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "orch.error.invalidTrigger",
                ));
            }
            self.set_trigger_enabled(id, false, now)?;
            self.append_event(
                None,
                id,
                1,
                "trigger.credential_intention_confirmed",
                &json!({"triggerId":id,"enabled":false}),
                now,
            )
            .map_err(|e| super::scheduler::store_msg_err(&e))?;
            return Ok(Some(
                json!({"triggerId":id,"enabled":false,"credentialReady":true}),
            ));
        }
        if let Some(value) = params.get("enabled") {
            let enabled = value.as_bool().ok_or_else(|| {
                OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidTrigger")
            })?;
            if params.as_object().is_none_or(|o| o.len() != 2) {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidTrigger",
                ));
            }
            if enabled {
                let raw = self
                    .conn
                    .query_row(
                        "SELECT config_json FROM automation_triggers WHERE id=?1 AND owner=?2",
                        rusqlite::params![id, owner],
                        |r| r.get::<_, String>(0),
                    )
                    .map_err(|e| {
                        store_err("check trigger credential requirement before resume", e)
                    })?;
                let cfg: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
                if !super::automation_rt::explicit_credentials_proven(&cfg) {
                    return Err(OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.invalidTrigger",
                    ));
                }
            }
            let changed=self.conn.execute("UPDATE automation_triggers SET enabled=?1,updated_at_ms=?2 WHERE id=?3 AND owner=?4",
                rusqlite::params![enabled,now,id,owner]).map_err(|e|store_err("toggle trigger",e))?;
            if changed != 1 {
                return Err(OrchestrationError::new(
                    ErrorCode::NotFound,
                    false,
                    "orch.error.triggerNotFound",
                ));
            }
            self.set_trigger_enabled(id, enabled, now)?;
            return Ok(Some(json!({"triggerId":id,"enabled":enabled})));
        }
        if params
            .get("requiredCredentialKey")
            .and_then(Value::as_str)
            .is_none_or(|key| key.trim().is_empty())
        {
            let unknown:bool = self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM automation_triggers WHERE id=?1 AND owner=?2 AND (NOT json_valid(config_json) OR json_type(config_json,'$.requiredCredentialKey') IS NULL))",
                rusqlite::params![id,owner],|r|r.get(0)
            ).map_err(|e|store_err("verify historical credential intention",e))?;
            if unknown {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidTrigger",
                ));
            }
        }
        Ok(None)
    }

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
            Ok(json!({"id":id,"kind":kind,"projectId":project,"timezone":timezone,"schedule":schedule,"objective":cfg["templateObjective"].as_str().unwrap_or_default(),"enabled":enabled,"budgetScopeKey":scope,"blockedReason":blocked,"credentialRequirementPending":!super::automation_rt::explicit_credentials_proven(&cfg),"credentialReviewRequired":cfg.is_object()&&cfg.get("requiredCredentialKey").is_none()}))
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
    fn r2850_webhook_counts_require_the_current_unlocked_main_and_never_replay() {
        let dir = tempfile::tempdir().unwrap();
        let main = AuthenticatedPrincipal::desktop_human("main", now_ms());
        let svc = OrchestrationService::open_persistent(dir.path(), "receipt-test").unwrap();
        svc.commit(|s| {
            s.conn.execute("INSERT INTO automation_triggers(id,kind,owner,project_id,timezone,schedule,config_json,enabled,updated_at_ms)
                VALUES('release','webhook',?1,'repo','UTC','webhook','{}',1,?2)",
                rusqlite::params![main.subject, now_ms()]).unwrap();
            s.conn.execute("INSERT INTO webhook_deliveries(delivery_id,trigger_id,received_at_ms,payload_sha256,state)
                 VALUES('private-delivery','release',?1,?2,'blocked_budget')",rusqlite::params![now_ms(),"1a".repeat(32)]).unwrap();
            Ok(())
        }).unwrap();
        let request = |params: Value| OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: "same-request".into(),
            command: "trigger.list".into(),
            params,
        };
        let query = |enabled: bool| {
            request(json!({"webhookReceipts":{
                "generation":svc.generation(),"triggerId":"release","projectId":"repo","enabled":enabled
            }}))
        };
        let list = || request(json!({"webhookReview":true,"generation":svc.generation()}));
        let ordinary = svc.execute(&main, request(json!({}))).result.unwrap();
        assert_eq!(ordinary.as_object().unwrap().len(), 1);
        assert_eq!(ordinary["triggers"][0]["id"], "release");
        assert_eq!(
            svc.execute(&main, list()).result.unwrap()["webhookReview"]["generation"],
            svc.generation()
        );
        let detached = AuthenticatedPrincipal::desktop_human("detached", now_ms());
        assert!(!svc.execute(&detached, query(true)).ok);
        let first = svc.execute(&main, query(true)).result.unwrap();
        assert_eq!(first["counts"]["blockedBudget"], 1);
        assert!(!first.to_string().contains("private-delivery"));
        let epoch = svc
            .capture_request_epoch(query(true).authority_key())
            .unwrap();
        svc.on_vault_locked(now_ms()).unwrap();
        assert!(!svc.execute(&main, query(true)).ok);
        assert!(
            svc.execute(&main, list())
                .result
                .unwrap()
                .get("webhookReview")
                .is_none()
        );
        svc.on_vault_unlocked();
        assert!(!svc.execute_at_epoch(&main, query(true), Ok(None), epoch).ok);
        svc.commit(|s| s.set_trigger_enabled("release", false, now_ms()))
            .unwrap();
        assert!(!svc.execute(&main, query(true)).ok);
        let next = svc.execute(&main, query(false)).result.unwrap();
        assert_eq!(next["counts"]["expired"], 1);
        assert_eq!(next["counts"]["blockedBudget"], 0);
    }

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
        // A historical record may have lost a user-declared requirement. An absent
        // key is not an authorization decision, including after reopening the DB.
        svc.commit(|s| {
            s.conn.execute("UPDATE automation_triggers SET config_json=json_remove(config_json,'$.requiredCredentialKey') WHERE id=?1", [&id]).unwrap();
            let registration=super::super::automation_rt::TriggerRegistration{
                id:id.clone(),kind:"cron".into(),owner:principal.subject.clone(),project_id:"repo".into(),
                timezone:"UTC".into(),schedule:"* * * * *".into(),template_objective:"Recurring work".into(),
                lead_agent:"Claude Code".into(),base_ref:"main".into(),required_credential_key:None
            };
            assert!(s.register_automation_trigger(&registration,now_ms()).is_err());
            assert!(!s.evaluate_trigger_host_conditions(&id,false)?.credentials_ok);
            assert_eq!(s.fire_cron_trigger(&id, 1, false, true, true, now_ms())?, super::super::automation_rt::TriggerFireOutcome::BlockedCredentials);
            Ok(())
        }).unwrap();
        assert_eq!(
            send("trigger.list", "legacy", json!({})).result.unwrap()["triggers"][0]["credentialReviewRequired"],
            true
        );
        assert!(
            !send(
                "trigger.register",
                "unsafe-resume",
                json!({"id":id,"enabled":true})
            )
            .ok
        );
        let mut registration = json!({"id":id,"kind":"cron","projectId":"repo","timezone":"UTC",
            "schedule":"* * * * *","templateObjective":"Recurring work","leadAgent":"Claude Code",
            "baseRef":"main","budgetScopeKey":scope,"estimatedTurnNano":"10","turnMode":"reserve"});
        assert!(!send("trigger.register", "missing", registration.clone()).ok);
        registration["requiredCredentialKey"] = Value::Null;
        assert!(!send("trigger.register", "explicit-null", registration).ok);
        assert_eq!(
            send("trigger.list", "still-pending", json!({}))
                .result
                .unwrap()["triggers"][0]["credentialReviewRequired"],
            true
        );
        let confirmation = send(
            "trigger.register",
            "confirm-legacy",
            json!({"id":id,"confirmNoCredentialRequired":true}),
        );
        assert!(confirmation.ok, "{confirmation:?}");
        assert_eq!(
            confirmation.result.unwrap(),
            json!({"triggerId":id,"enabled":false,"credentialReady":true})
        );
        assert!(
            !send(
                "trigger.register",
                "confirm-again",
                json!({"id":id,"confirmNoCredentialRequired":true})
            )
            .ok
        );
        assert_eq!(
            send("trigger.list", "reviewed", json!({})).result.unwrap()["triggers"][0]["credentialReviewRequired"],
            false
        );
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
        let reopened =
            OrchestrationService::open_persistent(dir.path(), "trigger-management").unwrap();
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
        drop(reopened);
        let restored =
            OrchestrationService::open_persistent(dir.path(), "restored-generation").unwrap();
        restored
            .with_store(|s| {
                let list = s
                    .list_owned_automation_triggers(&principal.subject)
                    .unwrap();
                assert_eq!(list[0]["enabled"], false);
                assert_eq!(list[0]["credentialReviewRequired"], false);
                Ok(())
            })
            .unwrap();
    }
}
