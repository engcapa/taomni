//! A committed domain operation is not an authorization token. Re-check its
//! current principal, grant lineage and Vault epoch before any cached receipt
//! can be released. Data-bearing reads must be requested afresh.
use super::contract::{
    AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest,
};
use super::dispatch_cmd::{DispatchHostContext, req_str};
use super::domain_auth::{is_desktop_human, resolve_caller_grant_and_root};
use super::store::OrchestrationStore;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

fn unauthorized() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::Unauthorized,
        false,
        "orch.error.domainReplayAuthorizationChanged",
    )
}

pub(super) fn current_binding(
    store: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    host: &DispatchHostContext,
    now: i64,
) -> Result<String, OrchestrationError> {
    binding_at(
        store,
        principal,
        req,
        host.vault_epoch,
        host.vault_locked,
        now,
    )
}

pub(super) fn binding_at(
    store: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    vault_epoch: u64,
    vault_locked: bool,
    now: i64,
) -> Result<String, OrchestrationError> {
    let action = req_str(&req.params, "action")?;
    super::domain_p2::check_hard_forbidden_action(&action, &req.params)?;
    let root = req
        .params
        .get("repoRoot")
        .or_else(|| req.params.get("worktreeRoot"))
        .or_else(|| req.params.get("rootDir"))
        .and_then(Value::as_str);
    let (mut grant, _) = resolve_caller_grant_and_root(
        store,
        principal,
        &action,
        root,
        vault_epoch,
        vault_locked,
        now,
    )?;
    if !grant.actions.contains(&action) {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.actionNotPermitted",
        ));
    }
    let lineage = if is_desktop_human(principal) {
        // The desktop grant is synthesized for each request. Its relative
        // expiry is not stable, but profile generation and Vault epoch are.
        grant.expires_at_ms = 0;
        None
    } else {
        Some(super::grant_lineage::dispatch_binding(
            store,
            principal.run_id.as_deref().ok_or_else(unauthorized)?,
            principal.dispatch_id.as_deref().ok_or_else(unauthorized)?,
            now,
        )?)
    };
    let mut material = json!({
        "version":1,"generation":store.generation(),"subject":principal.subject,
        "channel":principal.channel,"role":principal.role,"run":principal.run_id,
        "dispatch":principal.dispatch_id,"epoch":principal.epoch,
        "device":principal.device_id,"action":action,"grant":grant,"lineage":lineage
    });
    // Keep historical CLI bindings stable. A delegate receipt cannot be
    // replayed through the full CLI or vice versa, even with the same ID.
    if principal.audience == super::delegate_authority::AUDIENCE {
        material["audience"] = json!(principal.audience);
    }
    Ok(hex::encode(Sha256::digest(material.to_string().as_bytes())))
}

// Only known committed effects have replayable metadata. A DB row, file body,
// search result, source tree, plugin inventory or future personal-domain
// response must never be stored as an idempotency result.
fn effect_fields(action: &str) -> Option<&'static [&'static str]> {
    match action {
        "worktree.write" => Some(&["written", "path", "bytes"]),
        "document.edit" | "notes.write" => Some(&[
            "action",
            "path",
            "bytesWritten",
            "sha256",
            "undoAvailable",
            "restoreSha256",
            "restored",
            "undoId",
        ]),
        "archive.extract" => Some(&["extractedFiles", "totalBytes", "destDir"]),
        "backup.trigger" => Some(&["action", "backupId", "bytes", "sha256"]),
        "notification.send" => Some(&[
            "sent",
            "windowCount",
            "notificationId",
            "eventSeq",
            "channel",
            "eventQueued",
            "systemRequested",
            "deliveryConfirmed",
        ]),
        "clipboard.write_text" => Some(&["written", "bytes", "sanitized"]),
        "delegate.task" => Some(&["taskId", "state", "effectiveActions", "seq"]),
        "server.start" | "server.status" | "server.stop" => Some(&["serverId", "running"]),
        _ => None,
    }
}

pub(super) fn protect(binding: &str, action: &str, receipt: &Value) -> Value {
    if matches!(action, "document.edit" | "notes.write")
        && (receipt["state"] == "approval_required" || receipt.get("undoStatus").is_some())
    {
        return json!({"domainReplayBinding":binding,"result":Value::Null});
    }
    let result = effect_fields(action).map(|fields| {
        let mut out = Map::new();
        for key in fields {
            if let Some(value) = receipt.get(*key) {
                out.insert((*key).to_owned(), value.clone());
            }
        }
        if out.len() != receipt.as_object().map_or(0, Map::len) {
            out.insert("receiptRedacted".into(), json!(true));
        }
        Value::Object(out)
    });
    json!({"domainReplayBinding":binding,"result":result})
}

pub(super) fn release(binding: &str, stored: Value) -> Result<Value, OrchestrationError> {
    if stored["domainReplayBinding"].as_str() != Some(binding) {
        // Includes legacy full receipts and backup copies: neither proves
        // that the current grant may read the previous result.
        return Err(unauthorized());
    }
    let value = stored.get("result").filter(|v| v.is_object()).cloned();
    let mut reply = value.ok_or_else(|| {
        OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.domainReadReplayRequiresNewRequest",
        )
    })?;
    // Only the original local event receipt has these fields. Preserve
    // its legacy sent bit without reinterpreting it as desktop delivery.
    if reply.get("notificationId").is_some() || reply.get("sent").is_some() {
        let event = reply["notificationId"]
            .as_str()
            .and_then(|s| s.strip_prefix("notif-"));
        let seq = reply["eventSeq"].as_str();
        let count = reply["windowCount"].as_u64();
        if reply["sent"] != true
            || !event.is_some_and(|id| {
                uuid::Uuid::parse_str(id)
                    .is_ok_and(|v| v.get_version_num() == 4 && v.simple().to_string() == id)
            })
            || !seq.is_some_and(|s| s.parse::<u64>().is_ok_and(|n| n > 0 && s == n.to_string()))
            || !count.is_some_and(|n| {
                n > 0 && n <= super::domain_exec::DEFAULT_NOTIFICATION_LIMIT as u64
            })
        {
            return Err(unauthorized());
        }
        let mut expected = json!({"notificationId":reply["notificationId"],"sent":true,
            "windowCount":count,"eventSeq":seq});
        if reply.get("receiptRedacted").is_some() {
            expected["receiptRedacted"] = json!(true);
        }
        let legacy = reply == expected;
        super::domain_exec::mark_local_event(&mut expected);
        if !legacy && reply != expected {
            return Err(unauthorized());
        }
        reply = expected;
    }
    Ok(reply)
}

/// Last authority check for results carrying a live attempt's domain data.
/// The epoch check runs after waiting for the writer again, not beforehand.
pub(super) fn verify_live_release(
    service: &super::service::OrchestrationService,
    principal: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    result: &Value,
    vault_epoch: u64,
    verify_epoch: impl FnOnce() -> Result<(), OrchestrationError>,
) -> Result<(), OrchestrationError> {
    if req.command != "domain.execute" {
        return Ok(());
    }
    #[cfg(unix)]
    if req.params["action"] == super::git_branch_read::listing::ACTION {
        if service.is_vault_locked() || service.vault_epoch() != vault_epoch {
            return Err(unauthorized());
        }
        let store = service.store_guard()?;
        super::git_branch_read::listing::verify_release(
            &store,
            principal,
            &req.params,
            result,
            vault_epoch,
            super::store::now_ms(),
        )?;
        return verify_epoch();
    }
    if req.params["action"] == super::delegate_plan::STATUS {
        let store = service.store_guard()?;
        let now = super::store::now_ms();
        if service.is_vault_locked()
            || service.vault_epoch() != vault_epoch
            || super::delegate_authority::status::read(&store, principal, req, vault_epoch, now)?
                != *result
        {
            return Err(unauthorized());
        }
        return verify_epoch();
    }
    let docx = req.params["action"] == super::docx_read::ACTION;
    let file_metadata = matches!(
        req.params["action"].as_str(),
        Some(super::file_stat::ACTION | super::file_stat::LIST)
    );
    if !docx && !file_metadata && principal.dispatch_id.is_none() {
        return Ok(());
    }
    let store = service.store_guard()?;
    let now = super::store::now_ms();
    if docx {
        super::docx_read::verify_release(&store, principal, &req.params, result, vault_epoch, now)?;
    } else if file_metadata {
        #[cfg(unix)]
        if req.params["action"] == super::file_stat::LIST {
            super::file_stat::limit::guard(service, &store, principal, &req.params, vault_epoch)?;
        }
        super::file_stat::verify_release(&store, principal, &req.params, result, vault_epoch, now)?;
        #[cfg(unix)]
        if req.params["action"] == super::file_stat::LIST {
            super::file_stat::limit::guard(service, &store, principal, &req.params, vault_epoch)?;
        }
    } else if let (Some(run), Some(dispatch)) = (&principal.run_id, &principal.dispatch_id) {
        super::grant_lineage::dispatch_binding(&store, run, dispatch, now)?;
    }
    verify_epoch()
}

/// Retain the idempotency fence, not historic data or stale authorization.
pub(super) fn redact_legacy(store: &OrchestrationStore) -> rusqlite::Result<usize> {
    store.conn.execute(
        "UPDATE idempotency_keys SET receipt_json='{\"domainReceiptRedacted\":true}'
         WHERE command='domain.execute' AND receipt_json IS NOT NULL
           AND COALESCE(json_type(receipt_json,'$.domainReplayBinding'),'')!='text'
           AND COALESCE(json_extract(receipt_json,'$.domainReceiptRedacted'),0)!=1",
        [],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::contract::{ORCHESTRATION_PROTOCOL_V1, PrincipalRole};
    use crate::orchestration::service::OrchestrationService;
    use crate::orchestration::store::now_ms;
    use rusqlite::params;

    #[test]
    fn domain_receipt_replay_rechecks_live_authority_and_never_persists_read_body() {
        let dir = tempfile::tempdir().unwrap();
        let worktree = dir.path().join("tree");
        std::fs::create_dir(&worktree).unwrap();
        std::fs::write(worktree.join("readme.txt"), "private-replay-fixture").unwrap();
        let service = OrchestrationService::open_persistent(dir.path(), "replay-g").unwrap();
        let human = AuthenticatedPrincipal::desktop_human("main", now_ms());
        let exec = |principal: &AuthenticatedPrincipal, id: &str, command: &str, params: Value| {
            service.execute(
                principal,
                OrchestrationRequest {
                    protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                    request_id: id.into(),
                    command: command.into(),
                    params,
                },
            )
        };
        let run = exec(&human,"run","run.create",json!({"projectId":"r","baseRef":"main","objective":"Replay contract","leadAgent":"Claude Code"})).result.unwrap()["runId"].as_str().unwrap().to_owned();
        let task = exec(&human,"task","task.create",json!({"runId":run,"title":"Worker","agentId":"Claude Code","requestedScope":["workspace.read","worktree:read","notification.send"]})).result.unwrap()["taskId"].as_str().unwrap().to_owned();
        let claim = service.commit(|s| s.claim_next(now_ms())).unwrap().unwrap();
        service.commit(|s| {
            s.mark_dispatch_active(&claim.dispatch_id,now_ms())?;
            s.conn.execute(
                "INSERT INTO worktrees(id,run_id,task_id,repo_root,worktree_path,branch,base_commit,owner_dispatch_id,quarantined,created_at) VALUES('wt',?1,?2,?3,?3,'main','0000',?4,0,?5)",
                params![run,task,worktree.to_string_lossy().as_ref(),claim.dispatch_id,now_ms()],
            ).unwrap(); Ok(())
        }).unwrap();
        let worker = AuthenticatedPrincipal {
            subject: "worker-replay".into(),
            role: PrincipalRole::Worker,
            channel: "cli".into(),
            device_id: None,
            run_id: Some(run.clone()),
            dispatch_id: Some(claim.dispatch_id.clone()),
            epoch: Some(claim.epoch as u64),
            audience: "cli".into(),
            authenticated_at_ms: now_ms(),
        };
        let read = json!({"action":"workspace.read","path":"readme.txt"});
        let first = exec(&worker, "read", "domain.execute", read.clone());
        assert!(first.ok, "{first:?}");
        assert!(
            first
                .result
                .unwrap()
                .to_string()
                .contains("private-replay-fixture")
        );
        let replay = exec(&worker, "read", "domain.execute", read.clone());
        assert_eq!(replay.error.unwrap().code, ErrorCode::Conflict);
        assert!(replay.result.is_none());

        let note = json!({"action":"notification.send","title":"Replay fixture","body":"bounded-notification"});
        let sent = exec(&worker, "notification", "domain.execute", note.clone());
        assert!(sent.ok, "{sent:?}");
        let original = sent.result.unwrap();
        let repeat = exec(&worker, "notification", "domain.execute", note.clone());
        assert!(repeat.ok, "{repeat:?}");
        let cached = repeat.result.unwrap();
        assert_eq!(cached["notificationId"], original["notificationId"]);
        assert_eq!(cached["sent"], true);
        for result in [&original, &cached] {
            assert_eq!(result["channel"], "localEvent");
            assert_eq!(result["eventQueued"], true);
            assert_eq!(result["systemRequested"], false);
            assert_eq!(result["deliveryConfirmed"], false);
        }
        assert!(cached.get("body").is_none());
        service.commit(|s| {
            let (read_receipt,notify_receipt): (String,String)=s.conn.query_row(
                "SELECT (SELECT receipt_json FROM idempotency_keys WHERE request_id='read'),(SELECT receipt_json FROM idempotency_keys WHERE request_id='notification')",[],|r|Ok((r.get(0)?,r.get(1)?)),
            ).unwrap();
            assert!(!read_receipt.contains("private-replay-fixture"));
            assert!(!notify_receipt.contains("bounded-notification"));
            assert_eq!(s.conn.query_row("SELECT COUNT(*) FROM events WHERE event_type='domain.notification'",[],|r|r.get::<_,i64>(0)).unwrap(),1);
            s.conn.execute("UPDATE grants SET destinations_json='[\"local:workspace\"]' WHERE dispatch_id=?1",[&claim.dispatch_id]).unwrap();
            Ok(())
        }).unwrap();
        let narrowed = exec(&worker, "notification", "domain.execute", note.clone());
        assert_eq!(narrowed.error.unwrap().code, ErrorCode::Unauthorized);
        assert!(narrowed.result.is_none());
        service.commit(|s| {
            s.conn.execute("UPDATE grants SET destinations_json='[\"local:desktop\",\"local:workspace\"]' WHERE dispatch_id=?1",[&claim.dispatch_id]).unwrap();
            Ok(())
        }).unwrap();
        let before_lock = exec(
            &worker,
            "epoch-notification",
            "domain.execute",
            note.clone(),
        );
        assert!(before_lock.ok, "{before_lock:?}");
        service.on_vault_locked(now_ms()).unwrap();
        let locked = exec(
            &worker,
            "epoch-notification",
            "domain.execute",
            note.clone(),
        );
        assert_eq!(locked.error.unwrap().code, ErrorCode::VaultLocked);
        service.on_vault_unlocked();
        let new_epoch = exec(
            &worker,
            "epoch-notification",
            "domain.execute",
            note.clone(),
        );
        assert_eq!(new_epoch.error.unwrap().code, ErrorCode::Unauthorized);
        service
            .commit(|s| {
                s.conn
                    .execute(
                        "UPDATE grants SET revoked_at=?2 WHERE dispatch_id=?1",
                        params![claim.dispatch_id, now_ms()],
                    )
                    .unwrap();
                Ok(())
            })
            .unwrap();
        let revoked = exec(&worker, "read", "domain.execute", read);
        assert_eq!(revoked.error.unwrap().code, ErrorCode::Unauthorized);
        assert!(revoked.result.is_none());
        let revoked = exec(&worker, "notification", "domain.execute", note);
        assert_eq!(revoked.error.unwrap().code, ErrorCode::Unauthorized);
    }

    #[test]
    fn legacy_domain_receipts_are_scrubbed_but_keep_the_duplicate_fence() {
        let store = OrchestrationStore::open_in_memory("g").unwrap();
        store.conn.execute(r#"INSERT INTO idempotency_keys(generation,principal_id,command,request_id,args_hash,state,receipt_json,expires_at,created_at) VALUES('g','p','domain.execute','old','hash','committed','{"content":"historical-private-data"}',100,1)"#,[]).unwrap();
        assert_eq!(redact_legacy(&store).unwrap(), 1);
        assert_eq!(redact_legacy(&store).unwrap(), 0);
        let (state, receipt): (String, String) = store
            .conn
            .query_row(
                "SELECT state,receipt_json FROM idempotency_keys WHERE request_id='old'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(state, "committed");
        assert!(!receipt.contains("historical-private-data"));
        assert_eq!(
            release("binding", serde_json::from_str(&receipt).unwrap())
                .unwrap_err()
                .code,
            ErrorCode::Unauthorized
        );
    }
}
