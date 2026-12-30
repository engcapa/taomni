//! One-attempt, main-desktop approved SQLite metadata; no borrowed GUI session.
use super::approval::OperationPlan;
use super::contract::{
    AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest, PrincipalRole,
};
use super::domain_auth::{
    authorize_domain_action, is_desktop_human, resolve_caller_grant_and_root,
};
use super::policy::SensitivityLabel;
use super::scheduler::{IdempotencyCheck, store_err, store_msg_err};
use super::service::OrchestrationService;
use super::sqlite_object_projection::{Projection, identifier, project};
use super::store::{OrchestrationStore, now_ms};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

#[cfg(unix)]
pub(crate) mod owner;
mod receipt;
mod record;

pub(super) const ACTION: &str = "db.describe_table";

pub(super) fn matches_request(actor: &AuthenticatedPrincipal, req: &OrchestrationRequest) -> bool {
    !is_desktop_human(actor)
        && req.command == "domain.execute"
        && req.params["action"] == ACTION
        && req.params["engine"]
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case("sqlite"))
}

fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.sqliteObjectDenied",
    )
}

fn expired() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::Expired, false, "orch.error.approvalExpired")
}

#[derive(PartialEq, Eq)]
struct Target {
    lease: [u8; 32],
    coordinator: String,
    run: String,
    task: String,
    dispatch: String,
    epoch: i64,
    root: PathBuf,
    branch: String,
    grant_fingerprint: String,
    grant_expiry: i64,
}

struct Input<'a> {
    path: &'a str,
    table: &'a str,
    approval: Option<&'a str>,
}
impl<'a> Input<'a> {
    fn parse(req: &'a OrchestrationRequest) -> Result<Self, OrchestrationError> {
        if req.params["engine"] != "sqlite"
            || req.params.as_object().is_none_or(|p| {
                p.keys().any(|k| {
                    !matches!(
                        k.as_str(),
                        "action" | "engine" | "dbPath" | "tableName" | "approvalId"
                    )
                })
            })
        {
            return Err(denied());
        }
        let path = req.params["dbPath"].as_str().ok_or_else(denied)?;
        if path.len() > 512
            || path.contains(['\\', ':', '\0'])
            || path.chars().any(char::is_control)
            || path
                .split('/')
                .any(|part| part.is_empty() || part.starts_with('.') || part.ends_with([' ', '.']))
            || crate::viewer::paths::safe_relative(path).is_err()
        {
            return Err(denied());
        }
        let table = req.params["tableName"]
            .as_str()
            .filter(|s| identifier(s))
            .ok_or_else(denied)?;
        let approval = req
            .params
            .get("approvalId")
            .map(|v| {
                v.as_str()
                    .filter(|s| !s.is_empty() && s.len() <= 128)
                    .ok_or_else(denied)
            })
            .transpose()?;
        Ok(Self {
            path,
            table,
            approval,
        })
    }
    fn target_id(&self) -> String {
        format!("{} / {}", self.path, self.table)
    }
}

impl OrchestrationService {
    fn sqlite_epoch(&self, epoch: u64) -> Result<(), OrchestrationError> {
        if self.is_vault_locked() || self.vault_epoch() != epoch {
            return Err(OrchestrationError::new(
                ErrorCode::VaultLocked,
                false,
                "orch.error.vaultEpochChanged",
            ));
        }
        if self.is_frozen() {
            return Err(OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                "orch.error.runtimeShuttingDown",
            ));
        }
        Ok(())
    }
    fn sqlite_target(
        &self,
        store: &OrchestrationStore,
        actor: &AuthenticatedPrincipal,
        req: &OrchestrationRequest,
        input: &Input<'_>,
        epoch: u64,
    ) -> Result<Target, OrchestrationError> {
        self.sqlite_epoch(epoch)?;
        super::admission::authorize(store, actor, req)?;
        let (target, grant) = self.sqlite_dispatch(store, actor, epoch)?;
        let now = store.authorization_now(now_ms());
        let path = target.root.join(input.path);
        authorize_domain_action(
            store,
            &grant,
            ACTION,
            &[SensitivityLabel::Internal],
            "local:workspace",
            Some(&path),
            epoch,
            now,
        )?;
        authorize_domain_action(
            store,
            &grant,
            "worktree:read",
            &[SensitivityLabel::Public],
            "local",
            Some(&path),
            epoch,
            now,
        )?;
        Ok(target)
    }

    // A desktop receipt check needs the live dispatch and lineage, not file
    // contents. Keep all path checks on the actual Worker read above.
    fn sqlite_dispatch(
        &self,
        store: &OrchestrationStore,
        actor: &AuthenticatedPrincipal,
        epoch: u64,
    ) -> Result<(Target, super::policy::GrantScope), OrchestrationError> {
        self.sqlite_epoch(epoch)?;
        let now = store.authorization_now(now_ms());
        let caller = super::authority::resolve_bound_caller(store, actor)?;
        if actor.role != PrincipalRole::Worker
            || caller.task_role != "worker"
            || actor.channel != "local-ipc"
        {
            return Err(denied());
        }
        let (mut original, lease, lease_expiry) = self.leases.current_worker(
            self.generation(),
            self.instance_id(),
            &caller.dispatch_id,
            actor.epoch.ok_or_else(denied)?,
            now,
        )?;
        // Authentication time changes between CLI commands. The principal,
        // task, run, generation, dispatch, epoch and unique live lease must not.
        original.authenticated_at_ms = actor.authenticated_at_ms;
        if &original != actor || original.subject != format!("worker:{}", caller.task_id) {
            return Err(denied());
        }
        let rows = store
            .conn
            .prepare(
                "SELECT d.epoch,w.worktree_path,COALESCE(t.branch,'(worktree)'),r.coordinator_principal
             FROM dispatches d JOIN tasks t ON t.id=d.task_id AND t.active_dispatch_id=d.id
             JOIN runs r ON r.id=t.run_id AND r.state='active'
             JOIN worktrees w ON w.owner_dispatch_id=d.id AND w.run_id=t.run_id AND w.task_id=t.id
             WHERE d.id=?1 AND d.state='active' AND d.fenced_at IS NULL AND w.quarantined=0",
            )
            .and_then(|mut stmt| {
                stmt.query_map([&caller.dispatch_id], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()
            })
            .map_err(|e| store_err("find scoped SQLite worktree", e))?;
        let [(attempt_epoch, root, branch, coordinator)] = rows.as_slice() else {
            return Err(denied());
        };
        let (grant, effective_root) =
            resolve_caller_grant_and_root(store, actor, ACTION, None, epoch, false, now)?;
        if effective_root.as_deref() != Some(root) {
            return Err(denied());
        }
        let target = Target {
            grant_fingerprint: super::grant_lineage::dispatch_binding(
                store,
                &caller.run_id,
                &caller.dispatch_id,
                now,
            )?,
            lease,
            coordinator: coordinator.clone(),
            grant_expiry: grant.expires_at_ms.min(lease_expiry),
            run: caller.run_id,
            task: caller.task_id,
            dispatch: caller.dispatch_id,
            epoch: *attempt_epoch,
            root: PathBuf::from(root),
            branch: branch.clone(),
        };
        Ok((target, grant))
    }

    pub(super) fn read_sqlite_object(
        &self,
        actor: &AuthenticatedPrincipal,
        req: &OrchestrationRequest,
        epoch: u64,
    ) -> Result<(u64, Value), OrchestrationError> {
        super::domain_p2::check_hard_forbidden_action(ACTION, &req.params)?;
        let input = Input::parse(req)?;
        let target_id = input.target_id();
        let check = |store: &OrchestrationStore, target: &Target| {
            if self.sqlite_target(store, actor, req, &input, epoch)? != *target {
                return Err(denied());
            }
            if let Some(id) = input.approval {
                check_ticket(store, target, &target_id, id, false)?;
                receipt::require(store, target, epoch, id, false)?;
            }
            Ok(())
        };
        let target = {
            let store = self.store_guard()?;
            let target = self.sqlite_target(&store, actor, req, &input, epoch)?;
            if let Some(id) = input.approval {
                check_ticket(&store, &target, &target_id, id, false)?;
                receipt::require(&store, &target, epoch, id, false)?;
            }
            target
        };
        // Core admits at most one independent SQLite projection at a time.
        // Reject overload rather than queue raw DB images in memory.
        let _slot = self.sqlite_object_read.try_lock().map_err(|_| {
            OrchestrationError::new(ErrorCode::StoreBusy, true, "orch.error.storeBusy")
        })?;
        // Independent connection on a bounded private image, outside the Core writer.
        let deadline = Instant::now() + Duration::from_secs(3);
        let cancel = Arc::new(AtomicBool::new(false));
        let projected = std::thread::scope(|scope| {
            let (tx, rx) = mpsc::sync_channel(1);
            let token = cancel.clone();
            let root = &target.root;
            let path = input.path;
            let table = input.table;
            std::thread::Builder::new()
                .name("sqlite-metadata".into())
                .spawn_scoped(scope, move || {
                    let _ = tx.send(project(root, path, table, token, deadline));
                })
                .map_err(|_| denied())?;
            loop {
                match rx.recv_timeout(Duration::from_millis(25)) {
                    Ok(result) => return result,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return Err(denied()),
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        let status = if Instant::now() >= deadline {
                            Err(expired())
                        } else {
                            self.try_store_guard()
                                .and_then(|store| check(&store, &target))
                        };
                        if let Err(error) = status {
                            cancel.store(true, Ordering::Release);
                            return Err(error);
                        }
                    }
                }
            }
        })?;
        // Geometry and exact content are re-queried on each attempt; any
        // file or schema drift invalidates the old approval's canonical hash.
        let (_, result, ticket) = self.commit_admitted("domain.execute", epoch, |store| {
            check(store, &target)?;
            let now = store.authorization_now(now_ms());
            let principal_key = format!("{}:{}",actor.channel,actor.subject);
            if store.idempotency_check(&principal_key, &req.command, &req.request_id, &req.params, now)? != IdempotencyCheck::Proceed {
                return Err(OrchestrationError::new(ErrorCode::Conflict, false, "orch.error.sqliteFreshRequestRequired"));
            }
            let args = canonical_args(&input, &target, &projected, epoch);
            let (seq, result, ticket) = if let Some(id) = input.approval {
                store.consume_approval_bound(id, ACTION, &target_id, &args, Some(&target.dispatch), true, now)?;
                store.verify_consumed_approval_live(id, now)?;
                let seq = store.append_event(Some(&target.run), &target.dispatch, target.epoch, "domain.sqlite_metadata_read",
                    &json!({"taskId":target.task,"approvalId":id,"action":ACTION}), now)
                    .map_err(|e|store_msg_err(&e))?;
                receipt::consumed(store,&target,epoch,id,seq)?;
                let mut result = projected.value;
                result["state"] = json!("completed");
                (seq, result, id.to_owned())
            } else {
                let pending: i64 = store.conn.query_row(
                    "SELECT COUNT(*) FROM approvals WHERE dispatch_id=?1 AND command=?2 AND state='open' AND expires_at>?3",
                    params![target.dispatch,ACTION,now], |r|r.get(0)).map_err(|e|store_err("count SQLite approvals",e))?;
                if pending >= 4 { return Err(denied()); }
                let expires_at = target.grant_expiry.min(now + 60_000);
                if expires_at <= now { return Err(expired()); }
                let plan = OperationPlan {
                    run_id: target.run.clone(), task_id: target.task.clone(), dispatch_id: target.dispatch.clone(),
                    target_id: target_id.clone(), command: ACTION.into(), canonical_args: args,
                    person_only: true, owner_label: "main".into(), expires_at_ms: Some(expires_at),
                    preview: json!({"summary":projected.value.to_string(),"target":target_id,"branch":target.branch,"scope":"sqlite.table.metadata.once","receiptVersion":1}),
                };
                let (id, hash, seq) = store.create_approval(&plan, now)?;
                receipt::issued(store, &target, epoch, &id, &hash, &plan, seq)?;
                (seq, json!({"state":"approval_required","approvalId":id,"previewHash":hash}), id)
            };
            // Never replay approved schema metadata from persistent receipts.
            store.idempotency_commit(&principal_key,&req.command,&req.request_id,&ticket,&json!({"domainReceiptRedacted":true}))?;
            if self.sqlite_target(store, actor, req, &input, epoch)? != target {
                return Err(denied());
            }
            if input.approval.is_some() {
                receipt::require(store, &target, epoch, &ticket, true)?;
            } else {
                receipt::pending(store, &target, epoch, &ticket)?;
            }
            self.sqlite_epoch(epoch)?;
            Ok((seq,result,ticket))
        })?;
        let store = self.store_guard()?;
        if self.sqlite_target(&store, actor, req, &input, epoch)? != target {
            return Err(denied());
        }
        if input.approval.is_some() {
            check_ticket(&store, &target, &target_id, &ticket, true)?;
            store.verify_consumed_approval_live(&ticket, now_ms())?;
            receipt::require(&store, &target, epoch, &ticket, true)?;
        }
        let _gate = self.authority_guard("domain.execute", epoch)?;
        Ok((
            store.watermark_seq().map_err(|e| store_msg_err(&e))?,
            result,
        ))
    }
}

fn canonical_args(
    input: &Input<'_>,
    target: &Target,
    projection: &Projection,
    epoch: u64,
) -> Value {
    json!({"receiptVersion":1,"engine":"sqlite","dbPath":input.path,"tableName":input.table,
        "worktreeRoot":target.root,"fileIdentity":projection.file_id,"imageSha256":projection.image_sha256,
        "projection":projection.value,"vaultEpoch":epoch,"grantFingerprint":target.grant_fingerprint})
}

fn check_ticket(
    store: &OrchestrationStore,
    target: &Target,
    target_id: &str,
    id: &str,
    consumed: bool,
) -> Result<(), OrchestrationError> {
    // Distinguish a consumed ticket only after all exact target, current
    // approval authority and attempt checks match; never replay the data.
    let actual: Option<bool> = store
        .conn
        .query_row(
            "SELECT consumed_at IS NOT NULL FROM approvals WHERE id=?1 AND command=?2 AND target_id=?3
         AND run_id=?4 AND task_id=?5 AND dispatch_id=?6 AND state='allowed'
         AND person_only=1 AND owner_label='main' AND principal_ref='desktop-human'
         AND expires_at>?7 AND request_binding=CAST(?8 AS TEXT)",
            params![
                id,
                ACTION,
                target_id,
                target.run,
                target.task,
                target.dispatch,
                store.authorization_now(now_ms()),
                target.epoch
            ],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| store_err("check SQLite approval", e))?;
    match actual {
        Some(state) if state == consumed => Ok(()),
        Some(true) => Err(OrchestrationError::new(
            ErrorCode::Conflict,
            false,
            "orch.error.sqliteFreshRequestRequired",
        )),
        _ => Err(denied()),
    }
}

#[cfg(all(test, unix))]
#[path = "sqlite_object_service_tests.rs"]
mod tests;
