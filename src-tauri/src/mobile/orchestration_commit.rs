//! Durable, non-replayable asynchronous mobile Git commit intents and results.
use super::{
    orchestration_git::{
        CommitPublication, isolated_literal_commit, validate_commit_files, verify_publication,
    },
    orchestration_workspace::WorkspaceMutation,
    server::{ApiError, Service},
};
use crate::orchestration::{
    contract::{ErrorCode, OrchestrationError},
    scheduler::store_err,
    store::now_ms,
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Mutex,
};
use tokio_util::sync::CancellationToken;
const COMMAND: &str = "mobile.workspace.commit";
const MAX_ACTIVE: usize = 4;
#[derive(Default)]
pub(super) struct ActiveCommits(Mutex<HashMap<String, CancellationToken>>);
#[derive(Serialize)]
pub(super) struct Intent {
    pub expected_head: String,
    pub expected_branch: String,
    pub expected_worktree: String,
    pub files: Vec<String>,
    pub message: String,
    pub author_name: String,
    pub author_email: String,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Receipt {
    nonce: String,
    status: String,
    error: Option<String>,
    result: Option<Value>,
    #[serde(default)]
    publication: Option<CommitPublication>,
    // Older receipts carry no proof that ref publication was never attempted.
    #[serde(default)]
    preparing: bool,
    #[serde(default)]
    proposed_result: Option<Value>,
}
impl Receipt {
    fn value(&self, id: &str, target: &Path) -> Value {
        json!({"action":"commitJob","operationId":id,"targetDir":target,"status":self.status,"error":self.error,"result":self.result,"publication":self.publication})
    }
}
struct Record {
    generation: String,
    owner: String,
    id: String,
    target_hash: String,
    hash: String,
    state: String,
    receipt: Receipt,
}
fn digest(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}
fn target_hash(target: &Path) -> Result<String, ApiError> {
    Ok(digest(target.to_str().ok_or("path_denied")?))
}
fn op_id(raw: Option<&str>) -> Result<String, ApiError> {
    let raw = raw.ok_or("commit_client_upgrade_required")?;
    let id = uuid::Uuid::parse_str(raw).map_err(|_| "invalid_commit_operation")?;
    if id.to_string() != raw {
        return Err("invalid_commit_operation".into());
    }
    Ok(raw.into())
}
fn lookup(
    s: &Service,
    device: &str,
    target: &Path,
    id: Option<&str>,
) -> Result<Option<Record>, ApiError> {
    let prefix = format!("mobile-commit:{device}:");
    let hash = target_hash(target)?;
    s.core.state().core.orchestration.service().with_store(|store| {
        let row:Option<(String,String,String,String,String,String,String)>=store.conn.query_row(
            "SELECT generation,principal_id,request_id,entity_ref,args_hash,state,receipt_json FROM idempotency_keys
             WHERE command=?1 AND substr(principal_id,1,length(?2))=?2
             AND ((?3 IS NOT NULL AND request_id=?3) OR (?3 IS NULL AND entity_ref=?4))
             ORDER BY created_at DESC,rowid DESC LIMIT 1",params![COMMAND,prefix,id,hash],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?,r.get(6)?))).optional().map_err(|e|e.to_string())?;
        row.map(|(generation,owner,id,target_hash,hash,state,raw)|Ok(Record{generation,owner,id,target_hash,hash,state,receipt:serde_json::from_str(&raw).map_err(|_|"commit_receipt_unavailable".to_owned())?})).transpose()
    }).map_err(|_|"commit_receipt_unavailable".into())
}
fn err(message: &str) -> OrchestrationError {
    OrchestrationError::new(ErrorCode::Conflict, false, message)
}
fn persist_receipt(
    s: &Service,
    record: &Record,
    receipt: &Receipt,
) -> Result<(), OrchestrationError> {
    // A receipt is an observation of an authorized prior effect, not a new
    // mutation requested by a revoked device. Persist it even after revocation.
    s.core
        .state()
        .core
        .orchestration
        .service()
        .commit(|store| write_receipt(store, record, receipt))
}
fn write_receipt(
    store: &mut crate::orchestration::store::OrchestrationStore,
    record: &Record,
    receipt: &Receipt,
) -> Result<(), OrchestrationError> {
    let state = match receipt.status.as_str() {
        "unknown" | "running" | "cancelling" => "in_flight",
        _ => "committed",
    };
    let encoded = serde_json::to_string(receipt).map_err(|_| err("commit_receipt_unavailable"))?;
    let updated = store
        .conn
        .execute(
            "UPDATE idempotency_keys SET state=?1,receipt_json=?2
         WHERE generation=?3 AND principal_id=?4 AND command=?5 AND request_id=?6
           AND entity_ref=?7 AND args_hash=?8 AND state='in_flight'
           AND json_extract(receipt_json,'$.nonce')=?9",
            params![
                state,
                encoded,
                record.generation,
                record.owner,
                COMMAND,
                record.id,
                record.target_hash,
                record.hash,
                record.receipt.nonce
            ],
        )
        .map_err(|e| store_err("persist mobile commit result", e))?;
    if updated != 1 {
        return Err(err("commit_receipt_unavailable"));
    }
    Ok(())
}
struct JobGuard {
    runtime: std::sync::Arc<super::MobileRuntime>,
    nonce: String,
}
impl Drop for JobGuard {
    fn drop(&mut self) {
        if let Ok(mut active) = self.runtime.commit_jobs.0.lock() {
            active.remove(&self.nonce);
        }
    }
}
#[allow(clippy::too_many_arguments)]
pub(super) fn start(
    s: &Service,
    device: String,
    epoch: i64,
    vault_epoch: u64,
    generation: &str,
    target: PathBuf,
    operation: Option<&str>,
    intent: Intent,
) -> Result<Value, ApiError> {
    let id = op_id(operation)?;
    let target_hash = target_hash(&target)?;
    let hash = digest(&serde_json::to_string(&intent).map_err(|_| "invalid_commit_operation")?);
    let token = CancellationToken::new();
    let gate = WorkspaceMutation::begin(
        s,
        device.clone(),
        epoch,
        vault_epoch,
        generation,
        target.clone(),
    )?
    .with_cancellation(token.clone());
    let record =
        gate.with_authorized_device(|auth| {
            if let Some(record) = lookup(s, &device, &target, Some(&id))? {
                if record.hash != hash || record.target_hash != target_hash {
                    return Err("commit_request_mismatch".into());
                }
                return Ok(None);
            }
            let mut active = s
                .runtime
                .commit_jobs
                .0
                .lock()
                .map_err(|_| "commit_receipt_unavailable")?;
            if active.len() >= MAX_ACTIVE {
                return Err("commit_busy".into());
            }
            let record = Record {
                generation: generation.into(),
                owner: format!("mobile-commit:{device}:{epoch}"),
                id: id.clone(),
                target_hash,
                hash,
                state: "in_flight".into(),
                receipt: Receipt {
                    nonce: uuid::Uuid::new_v4().to_string(),
                    status: "running".into(),
                    error: None,
                    result: None,
                    publication: None,
                    preparing: true,
                    proposed_result: None,
                },
            };
            let service = s.core.state().core.orchestration.service();
            service
                .commit_admitted(COMMAND, vault_epoch, |store| {
                    gate.check_locked(auth).map_err(|e| err(&e.0))?;
                    let unresolved: bool = store
                        .conn
                        .query_row(
                            "SELECT EXISTS(SELECT 1 FROM idempotency_keys
                    WHERE command=?1 AND entity_ref=?2 AND state='in_flight')",
                            params![COMMAND, record.target_hash],
                            |r| r.get(0),
                        )
                        .map_err(|e| store_err("check unresolved commit", e))?;
                    if unresolved {
                        return Err(err("commit_outcome_unresolved"));
                    }
                    let encoded = serde_json::to_string(&record.receipt)
                        .map_err(|_| err("commit_receipt_unavailable"))?;
                    store.conn.execute(
                "INSERT INTO idempotency_keys(generation,principal_id,command,request_id,
                    args_hash,state,entity_ref,receipt_json,expires_at,created_at)
                 VALUES(?1,?2,?3,?4,?5,'in_flight',?6,?7,?8,?9)",
                params![record.generation,record.owner,COMMAND,record.id,record.hash,
                    record.target_hash,encoded,i64::MAX,now_ms()],
            ).map_err(|e|store_err("prepare mobile commit",e))?;
                    Ok(())
                })
                .map_err(|e| e.message_key)?;
            active.insert(record.receipt.nonce.clone(), token.clone());
            Ok(Some(record))
        })?;
    let Some(record) = record else {
        return gate.with_authorized_device(|auth| {
            let value = status(s, &device, &target, Some(&id), false)?;
            gate.check_locked(auth)?;
            Ok(value)
        });
    };
    let initial = record.receipt.value(&id, &target);
    let s = s.clone();
    let guard = JobGuard {
        runtime: s.runtime.clone(),
        nonce: record.receipt.nonce.clone(),
    };
    let gate = std::sync::Arc::new(gate);
    let worker = gate.clone();
    tokio::task::spawn_blocking(move || {
        let _guard = guard;
        let gate = worker;
        let mut receipt = record.receipt.clone();
        let result = (|| -> Result<Value, ApiError> {
            gate.check()?;
            let files = validate_commit_files(&target, &intent.files)?;
            let (head, committed) = isolated_literal_commit(
                &gate,
                &target,
                &intent,
                &files,
                |publication, changed| {
                    receipt.preparing = false;
                    receipt.proposed_result = Some(
                        json!({"headOid":publication.candidate_head_oid,
                        "committedFiles":changed,"authorName":intent.author_name,"authorEmail":intent.author_email}),
                    );

                    receipt.publication = Some(publication);
                    persist_receipt(&s, &record, &receipt)
                        .map_err(|_| "commit_receipt_unavailable".into())
                },
            )?;
            Ok(
                json!({"headOid":head,"committedFiles":committed,"authorName":intent.author_name,"authorEmail":intent.author_email}),
            )
        })();
        receipt.preparing = false;
        match result {
            Ok(value) => {
                receipt.status = "succeeded".into();
                receipt.result = Some(value);
            }
            Err(error) => {
                receipt.status = if error.0 == "workspace_outcome_unresolved" {
                    "unknown"
                } else if token.is_cancelled() {
                    "cancelled"
                } else {
                    "failed"
                }
                .into();
                receipt.error = Some(error.0);
            }
        }
        if persist_receipt(&s, &record, &receipt).is_err() {
            tracing::warn!("Mobile commit terminal receipt unavailable; retain durable intent");
        }
    });
    gate.check().map_err(|_| "workspace_outcome_unresolved")?;
    Ok(initial)
}
/// Status can observe this pairing's prior authorized operation across Core
/// restarts and operate epochs; it never admits a new operation or peer data.
pub(super) fn status(
    s: &Service,
    device: &str,
    target: &Path,
    operation: Option<&str>,
    cancel: bool,
) -> Result<Value, ApiError> {
    if cancel && operation.is_none() {
        return Err("invalid_commit_operation".into());
    }
    let id = operation.map(|v| op_id(Some(v))).transpose()?;
    let target_hash = target_hash(target)?;
    let found = lookup(s, device, target, id.as_deref())?;
    if found.is_none() || (id.is_none() && found.as_ref().is_some_and(|r| r.state != "in_flight")) {
        let unresolved=s.core.state().core.orchestration.service().with_store(|store|store.conn.query_row("SELECT EXISTS(SELECT 1 FROM idempotency_keys WHERE command=?1 AND entity_ref=?2 AND state='in_flight')",params![COMMAND,target_hash],|r|r.get::<_,bool>(0)).map_err(|e|e.to_string())).map_err(|_|"commit_receipt_unavailable")?;
        if unresolved || found.is_none() {
            return Ok(
                json!({"action":"commitJob","operationId":id,"targetDir":target,"status":if unresolved{"unknown"}else{"idle"}}),
            );
        }
    }
    let mut record = found.ok_or("commit_receipt_unavailable")?;
    if record.target_hash != target_hash {
        return Err("commit_request_mismatch".into());
    }
    if record.state == "in_flight" {
        let token = s
            .runtime
            .commit_jobs
            .0
            .lock()
            .map_err(|_| "commit_receipt_unavailable")?
            .get(&record.receipt.nonce)
            .cloned();
        if let Some(token) = token {
            if cancel {
                token.cancel();
            }
            if token.is_cancelled() {
                record.receipt.status = "cancelling".into();
            }
        } else if let Some(latest) = lookup(s, device, target, Some(&record.id))? {
            record = latest;
            if record.state == "in_flight"
                && record.receipt.preparing
                && record.receipt.publication.is_none()
            {
                // This version requires a durable candidate before update-ref.
                // A retired worker with this phase cannot have advanced HEAD.
                let mut cancelled = record.receipt.clone();
                cancelled.preparing = false;
                cancelled.status = "cancelled".into();
                persist_receipt(s, &record, &cancelled)
                    .map_err(|_| "commit_receipt_unavailable")?;
                record.receipt = cancelled;
            } else if record.state == "in_flight" {
                record.receipt.status = "unknown".into();
                record.receipt.error = Some("commit_outcome_unresolved".into());
            }
        } else {
            return Err("commit_receipt_unavailable".into());
        }
    }
    Ok(record.receipt.value(&record.id, target))
}

/// Explicit human recovery for an interrupted ref/index publication. A status
/// poll never chooses an outcome. No Git mutation is retried by this route.
pub(super) fn reconcile(
    s: &Service,
    gate: &WorkspaceMutation,
    device: &str,
    target: &Path,
    operation: Option<&str>,
    candidate: &str,
    vault_epoch: u64,
) -> Result<Value, ApiError> {
    let id = op_id(operation)?;
    let service = s.core.state().core.orchestration.service();
    let record = gate.with_authorized_device(|auth| {
        let record = lookup(s, device, target, Some(&id))?.ok_or("commit_request_mismatch")?;
        if record.target_hash != target_hash(target)?
            || record.generation != service.generation()
            || record.state != "in_flight"
            || record.receipt.preparing
            || record
                .receipt
                .publication
                .as_ref()
                .is_none_or(|p| p.candidate_head_oid != candidate)
        {
            return Err("commit_request_mismatch".into());
        }
        if s.runtime
            .commit_jobs
            .0
            .lock()
            .map_err(|_| "commit_receipt_unavailable")?
            .contains_key(&record.receipt.nonce)
        {
            return Err("commit_busy".into());
        }
        gate.check_locked(auth)?;
        Ok(record)
    })?;
    let publication = record
        .receipt
        .publication
        .as_ref()
        .ok_or("commit_outcome_unresolved")?;
    verify_publication(gate, target, publication, |published| {
        let mut receipt = record.receipt.clone();
        receipt.error = None;
        if published {
            let result = receipt
                .proposed_result
                .take()
                .ok_or("commit_outcome_unresolved")?;
            if result["headOid"] != candidate {
                return Err("commit_outcome_unresolved".into());
            }
            receipt.status = "succeeded".into();
            receipt.result = Some(result);
        } else {
            receipt.status = "cancelled".into();
            receipt.result = None;
        }
        gate.with_authorized_device(|auth| {
            service
                .commit_for_request("mobile.workspace.reconcile", vault_epoch, |store| {
                    gate.check_locked(auth).map_err(|e| err(&e.0))?;
                    write_receipt(store, &record, &receipt)?;
                    store.conn.execute(
                    "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                     VALUES(?1,?2,?3,'commit_reconciled',?4,?5)",
                    params![id,device,COMMAND,receipt.status,now_ms()]
                ).map_err(|e|store_err("audit commit reconciliation",e))?;
                    Ok(())
                })
                .map_err(|e| e.message_key)?;
            gate.check_locked(auth)?;
            Ok(receipt.value(&id, target))
        })
    })
}
