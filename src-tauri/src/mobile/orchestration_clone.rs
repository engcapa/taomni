//! Bounded asynchronous clone jobs. The Core owns the process tree, temporary
//! directory and durable idempotency fence, never the HTTP request or browser.
use super::{
    auth::DeviceCapability,
    orchestration_git::{resolve_authorized_workspace_target, validate_clone_source},
    orchestration_workspace::VaultFence,
    server::{ApiError, Service},
};
use crate::orchestration::{
    contract::{ErrorCode, OrchestrationError},
    scheduler::store_err,
    store::now_ms,
};
use crate::plugin::host::ManagedProcessContainment;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

#[path = "orchestration_clone_command.rs"]
mod command;
use command::build_command;

const COMMAND: &str = "mobile.workspace.clone";
const MAX_ACTIVE: usize = 4;
const TIMEOUT: Duration = Duration::from_secs(180);
const TERMINATION_TIMEOUT: Duration = Duration::from_secs(5);
const MARKER: &str = "taomni-mobile-clone-receipt";

#[derive(Default)]
// The key is Core's durable receipt nonce, not the caller's operation ID.
pub(super) struct ActiveClones(Mutex<HashMap<String, CancellationToken>>);

#[derive(Clone)]
struct Binding {
    generation: String,
    owner: String,
    device: String,
    epoch: i64,
    target: PathBuf,
    target_hash: String,
    vault_epoch: u64,
    vault_fence: Option<Arc<VaultFence>>,
}

impl Binding {
    fn new(s: &Service, device: String, epoch: i64, target: PathBuf) -> Result<Self, ApiError> {
        let app = s.core.state();
        let service = app.core.orchestration.service();
        let target_hash = digest(target.to_str().ok_or("path_denied")?);
        Ok(Self {
            generation: service.generation().to_owned(),
            owner: format!("mobile-clone:{device}:{epoch}"),
            device,
            epoch,
            target,
            target_hash,
            vault_epoch: service.vault_epoch(),
            vault_fence: None,
        })
    }
    fn recheck(&self, s: &Service, source: &str) -> Result<(), &'static str> {
        let service = s.core.state().core.orchestration.service();
        if s.cancel.is_cancelled()
            || service.is_frozen()
            || service.is_vault_locked()
            || service.generation() != self.generation
            || service.vault_epoch() != self.vault_epoch
        {
            return Err("clone_revoked");
        }
        if self
            .vault_fence
            .as_ref()
            .is_none_or(|fence| fence.check(s).is_err())
        {
            return Err("clone_revoked");
        }
        let roots = s.runtime.authorized_workspace_roots(service.data_dir());
        let raw = self.target.to_str().ok_or("clone_revoked")?;
        if resolve_authorized_workspace_target(raw, &roots)
            .ok()
            .as_ref()
            != Some(&self.target)
            || validate_clone_source(source, &roots, &s.runtime.allowed_clone_origins())
                .ok()
                .as_deref()
                != Some(source)
        {
            return Err("clone_revoked");
        }
        Ok(())
    }
    fn device_live(&self, auth: &super::auth::Auth) -> bool {
        auth.handover_epoch(&self.device) == Some(self.epoch)
            && auth.has_capability(&self.device, DeviceCapability::Operate)
    }
}

fn digest(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Receipt {
    nonce: String,
    status: String,
    error: Option<String>,
    host_proxy_used: bool,
    cleanup_pending: bool,
}

impl Receipt {
    fn value(&self, id: &str, target: &Path) -> Value {
        json!({
            "action":"cloneJob", "operationId":id, "status":self.status,
            "targetDir":target, "error":self.error, "hostProxyUsed":self.host_proxy_used,
            "setupScriptsExecuted":false, "cleanupPending":self.cleanup_pending,
        })
    }

    fn terminal(&mut self, status: &str, error: Option<&str>, cleanup_pending: bool) {
        self.status = status.into();
        self.error = error.map(str::to_owned);
        self.cleanup_pending = cleanup_pending;
    }
}

fn receipt_error() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::Conflict, false, "clone_receipt_unavailable")
}

fn read_receipt(
    s: &Service,
    binding: &Binding,
    operation: Option<&str>,
) -> Result<Option<(String, String, String, Receipt)>, ApiError> {
    s.core
        .state()
        .core
        .orchestration
        .service()
        .with_store(|store| {
            let row: Option<(String, String, String, String)> = store
                .conn
                .query_row(
                    "SELECT request_id,args_hash,state,receipt_json FROM idempotency_keys
             WHERE generation=?1 AND principal_id=?2 AND command=?3 AND entity_ref=?4
             AND (?5 IS NULL OR request_id=?5) ORDER BY created_at DESC,rowid DESC LIMIT 1",
                    params![
                        binding.generation,
                        binding.owner,
                        COMMAND,
                        binding.target_hash,
                        operation
                    ],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            row.map(|(id, hash, state, raw)| {
                let receipt = serde_json::from_str(&raw)
                    .map_err(|_| "clone_receipt_unavailable".to_owned())?;
                Ok((id, hash, state, receipt))
            })
            .transpose()
        })
        .map_err(|_| "clone_receipt_unavailable".into())
}

/// Reconciliation may observe the exact receipt from this authenticated
/// pairing's former operate epoch. This never transfers execution authority.
fn prior_binding(s: &Service, binding: &Binding, id: &str) -> Result<Option<Binding>, ApiError> {
    let prefix = format!("mobile-clone:{}:", binding.device);
    let owners =
        s.core
            .state()
            .core
            .orchestration
            .service()
            .with_store(|store| {
                let mut stmt = store.conn.prepare(
            "SELECT principal_id FROM idempotency_keys WHERE generation=?1 AND command=?2
             AND request_id=?3 AND entity_ref=?4 AND substr(principal_id,1,length(?5))=?5
             AND principal_id!=?6 LIMIT 2",
        ).map_err(|e| e.to_string())?;
                let rows = stmt
                    .query_map(
                        params![
                            binding.generation,
                            COMMAND,
                            id,
                            binding.target_hash,
                            prefix,
                            binding.owner
                        ],
                        |r| r.get::<_, String>(0),
                    )
                    .map_err(|e| e.to_string())?;
                rows.collect::<Result<Vec<_>, _>>()
                    .map_err(|e| e.to_string())
            })
            .map_err(|_| "clone_receipt_unavailable")?;
    match owners.as_slice() {
        [] => Ok(None),
        [owner] => {
            let epoch = owner
                .strip_prefix(&prefix)
                .and_then(|s| s.parse::<i64>().ok())
                .filter(|epoch| *epoch >= 0 && *epoch < binding.epoch)
                .ok_or("clone_receipt_unavailable")?;
            let mut previous = binding.clone();
            previous.owner = owner.clone();
            previous.epoch = epoch;
            Ok(Some(previous))
        }
        _ => Err("clone_receipt_unavailable".into()),
    }
}

fn store_terminal(
    s: &Service,
    binding: &Binding,
    id: &str,
    receipt: &Receipt,
) -> Result<(), ApiError> {
    let done = receipt.status != "unknown";
    let changed = s
        .core
        .state()
        .core
        .orchestration
        .service()
        .commit(|store| {
            let changed = store
                .conn
                .execute(
                    "UPDATE idempotency_keys SET state=?6,receipt_json=?7
             WHERE generation=?1 AND principal_id=?2 AND command=?3 AND request_id=?4
             AND entity_ref=?5 AND state='in_flight'",
                    params![
                        binding.generation,
                        binding.owner,
                        COMMAND,
                        id,
                        binding.target_hash,
                        if done { "committed" } else { "in_flight" },
                        serde_json::to_string(receipt).map_err(|_| receipt_error())?
                    ],
                )
                .map_err(|e| store_err("settle mobile clone", e))?;
            if changed == 1 {
                store.conn.execute(
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
                 VALUES(?1,?2,?3,'clone_finished',?4,?5)",
                params![id,binding.owner,COMMAND,receipt.status,now_ms()],
            ).map_err(|e| store_err("audit mobile clone outcome",e))?;
            }
            Ok(changed)
        })
        .map_err(|_| "clone_receipt_unavailable")?;
    if changed != 1 {
        return Err("clone_receipt_unavailable".into());
    }
    Ok(())
}

fn id_or_new(raw: Option<&str>) -> Result<String, ApiError> {
    let id = match raw {
        Some(raw) => uuid::Uuid::parse_str(raw).map_err(|_| "invalid_clone_operation")?,
        None => uuid::Uuid::new_v4(),
    };
    Ok(id.to_string())
}

/// Acquire Vault admission before the device lock. Persist the exact
/// source/target/epoch binding before scheduling any child. A retry returns
/// the old receipt instead of restarting network I/O.
pub(super) fn start(
    s: &Service,
    device: String,
    epoch: i64,
    request_vault_epoch: u64,
    generation: &str,
    target: PathBuf,
    source: String,
    proxy: Option<String>,
    requested_id: Option<&str>,
) -> Result<Value, ApiError> {
    let deadline = Instant::now() + TIMEOUT;
    let fence = VaultFence::begin(s, request_vault_epoch, deadline)?;
    let auth = s.runtime.auth.lock().map_err(|_| "clone_revoked")?;
    let mut binding = Binding::new(s, device, epoch, target)?;
    if binding.generation != generation || !binding.device_live(&auth) {
        return Err("clone_revoked".into());
    }
    binding.vault_epoch = request_vault_epoch;
    binding.vault_fence = Some(Arc::new(fence));
    binding.recheck(s, &source)?;
    if requested_id.is_none() {
        if binding.target.symlink_metadata().is_ok() {
            return Err("workspace_already_exists".into());
        }
        // A cached client that predates clone jobs cannot retain/reconcile an
        // operation ID. Reject before any effect rather than reporting a false
        // synchronous success.
        return Err("clone_client_upgrade_required".into());
    }
    let id = id_or_new(requested_id)?;
    let fingerprint = digest(&json!([binding.target_hash, source]).to_string());
    if let Some((_, hash, _, _)) = read_receipt(s, &binding, Some(&id))? {
        if hash != fingerprint {
            return Err("clone_request_mismatch".into());
        }
        return status(s, &binding.device, epoch, &binding.target, Some(&id), false);
    }
    // An old operation ID is a receipt lookup, not a new execution intent.
    if prior_binding(s, &binding, &id)?.is_some() {
        return Err("clone_request_mismatch".into());
    }
    if binding.target.symlink_metadata().is_ok() {
        return Err("workspace_already_exists".into());
    }
    let mut active = s
        .runtime
        .clone_jobs
        .0
        .lock()
        .map_err(|_| "clone_receipt_unavailable")?;
    if active.len() >= MAX_ACTIVE {
        return Err("clone_busy".into());
    }
    let token = CancellationToken::new();
    let receipt = Receipt {
        nonce: uuid::Uuid::new_v4().to_string(),
        status: "running".into(),
        error: None,
        host_proxy_used: proxy.is_some(),
        cleanup_pending: false,
    };
    if active.contains_key(&receipt.nonce) {
        return Err("clone_receipt_unavailable".into());
    }
    s.core
        .state()
        .core
        .orchestration
        .service()
        .commit_for_request(COMMAND, request_vault_epoch, |store| {
            binding.recheck(s, &source).map_err(|message| {
                OrchestrationError::new(ErrorCode::Unauthorized, false, message)
            })?;
            // Do not allow a fresh operation ID to evade an unresolved operation
            // on this exact destination, even under another device/generation.
            let busy: bool = store
                .conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM idempotency_keys WHERE command=?1
             AND entity_ref=?2 AND state='in_flight')",
                    params![COMMAND, binding.target_hash],
                    |r| r.get(0),
                )
                .map_err(|e| store_err("check unresolved mobile clone", e))?;
            if busy {
                return Err(OrchestrationError::new(
                    ErrorCode::Conflict,
                    false,
                    "clone_outcome_unresolved",
                ));
            }
            store.conn.execute(
            "INSERT INTO idempotency_keys(generation,principal_id,command,request_id,args_hash,
                state,entity_ref,receipt_json,expires_at,created_at)
             VALUES(?1,?2,?3,?4,?5,'in_flight',?6,?7,?8,?9)",
            params![binding.generation,binding.owner,COMMAND,id,fingerprint,binding.target_hash,
                serde_json::to_string(&receipt).map_err(|_| receipt_error())?,i64::MAX,now_ms()],
        ).map_err(|e| store_err("prepare mobile clone",e))?;
            store
                .conn
                .execute(
                    "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
             VALUES(?1,?2,?3,'clone_intent_prepared','pending',?4)",
                    params![id, binding.owner, COMMAND, now_ms()],
                )
                .map_err(|e| store_err("audit mobile clone intent", e))?;
            Ok(())
        })
        .map_err(|e| e.message_key)?;
    active.insert(receipt.nonce.clone(), token.clone());
    drop(active);
    let initial = receipt.value(&id, &binding.target);
    let s = s.clone();
    tokio::task::spawn_blocking(move || {
        // Dropping the worker on unwind removes only its own active entry.
        let _guard = JobGuard {
            runtime: s.runtime.clone(),
            nonce: receipt.nonce.clone(),
        };
        let mut receipt = receipt;
        run_clone(
            &s,
            &binding,
            &source,
            proxy.as_deref(),
            &token,
            deadline,
            &mut receipt,
        );
        if store_terminal(&s, &binding, &id, &receipt).is_err() {
            tracing::warn!(
                "Mobile clone could not persist its terminal receipt; outcome requires reconciliation"
            );
        }
    });
    Ok(initial)
}

struct JobGuard {
    runtime: Arc<super::MobileRuntime>,
    nonce: String,
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        if let Ok(mut jobs) = self.runtime.clone_jobs.0.lock() {
            jobs.remove(&self.nonce);
        }
    }
}

fn cancellation(
    s: &Service,
    binding: &Binding,
    source: &str,
    token: &CancellationToken,
    deadline: Instant,
) -> Result<(), &'static str> {
    let auth = s.runtime.auth.lock().map_err(|_| "clone_revoked")?;
    check_admission(s, binding, source, token, deadline, &auth)
}

fn check_admission(
    s: &Service,
    binding: &Binding,
    source: &str,
    token: &CancellationToken,
    deadline: Instant,
    auth: &super::auth::Auth,
) -> Result<(), &'static str> {
    if token.is_cancelled() {
        return Err("clone_cancelled");
    }
    if Instant::now() >= deadline {
        return Err("clone_timeout");
    }
    if !binding.device_live(auth) {
        return Err("clone_revoked");
    }
    binding.recheck(s, source)?;
    // Revalidation performs filesystem/profile reads. Do not use a deadline
    // sampled before them to authorize a late spawn or publication.
    if Instant::now() >= deadline {
        return Err("clone_timeout");
    }
    Ok(())
}

fn failed(receipt: &mut Receipt, message: &str) {
    receipt.terminal(
        if message == "clone_cancelled" || message == "clone_revoked" {
            "cancelled"
        } else {
            "failed"
        },
        Some(message),
        false,
    );
}

fn fail_stage(receipt: &mut Receipt, message: &str, stage: tempfile::TempDir) {
    failed(receipt, message);
    receipt.cleanup_pending = stage.close().is_err();
}

fn private_stage(binding: &Binding) -> std::io::Result<tempfile::TempDir> {
    let parent = binding
        .target
        .parent()
        .ok_or_else(|| std::io::Error::other("missing parent"))?;
    fs::create_dir_all(parent)?;
    tempfile::Builder::new()
        .prefix(".taomni-clone-")
        .tempdir_in(parent)
}

fn run_clone(
    s: &Service,
    binding: &Binding,
    source: &str,
    proxy: Option<&str>,
    token: &CancellationToken,
    deadline: Instant,
    receipt: &mut Receipt,
) {
    let auth = match s.runtime.auth.lock() {
        Ok(auth) => auth,
        Err(_) => return failed(receipt, "clone_revoked"),
    };
    if let Err(error) = check_admission(s, binding, source, token, deadline, &auth) {
        return failed(receipt, error);
    }
    if binding.target.symlink_metadata().is_ok() {
        return failed(receipt, "workspace_already_exists");
    }
    let Ok(tmp) = private_stage(binding) else {
        return failed(receipt, "workspace_create_failed");
    };
    let staged = tmp.path().join("repo");
    let home = tmp.path().join("home");
    if fs::create_dir(&home).is_err() {
        return fail_stage(receipt, "workspace_create_failed", tmp);
    }
    let Some(mut cmd) = build_command(&home, &staged, source, proxy) else {
        return fail_stage(receipt, "clone_git_unavailable", tmp);
    };
    let Ok(mut containment) = ManagedProcessContainment::prepare(&mut cmd) else {
        return fail_stage(receipt, "clone_containment_unavailable", tmp);
    };
    // On Windows preparation starts suspended; on Unix the parent-death
    // watchdog and private process group exist before the Git image runs.
    if let Err(error) = check_admission(s, binding, source, token, deadline, &auth) {
        return fail_stage(receipt, error, tmp);
    }
    let Some(fence) = binding.vault_fence.as_ref() else {
        return fail_stage(receipt, "clone_revoked", tmp);
    };
    let (mut child, attached) = match fence.with_current(s, || {
        let child = cmd.spawn().map_err(|_| "git_clone_failed")?;
        let attached = containment.attach(&child).is_ok();
        Ok((child, attached))
    }) {
        Ok(child) => child,
        Err(error) => {
            return fail_stage(
                receipt,
                if error.0 == "git_clone_failed" {
                    "git_clone_failed"
                } else {
                    "clone_revoked"
                },
                tmp,
            );
        }
    };
    if !attached {
        let _ = child.kill();
        containment.terminate();
        drop(auth);
        if containment
            .terminate_confirmed(&mut child, Instant::now() + TERMINATION_TIMEOUT)
            .is_err()
        {
            let _ = tmp.keep();
            receipt.terminal("unknown", Some("clone_termination_unconfirmed"), true);
        } else {
            let cleanup = tmp.close().is_err();
            receipt.terminal("failed", Some("clone_containment_unavailable"), cleanup);
        }
        return;
    }
    drop(auth);
    let outcome = loop {
        if let Err(error) = cancellation(s, binding, source, token, deadline) {
            break Err(error);
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                break if status.success() {
                    Ok(())
                } else {
                    Err("git_clone_failed")
                };
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => break Err("git_clone_failed"),
        }
    };
    // EOF/leader exit is not proof of network/process-tree termination. Kill
    // any residual helper (including the watchdog) and verify before cleanup
    // or publication. Unknown ownership leaves a quarantined staging dir.
    if containment
        .terminate_confirmed(&mut child, Instant::now() + TERMINATION_TIMEOUT)
        .is_err()
    {
        let _ = tmp.keep();
        receipt.terminal("unknown", Some("clone_termination_unconfirmed"), true);
        return;
    }
    if let Err(error) = outcome {
        return fail_stage(receipt, error, tmp);
    }
    // Final authority and cancellation check linearizes no-replace publish
    // with device revocation and the cancel action (both take this lock).
    let auth = match s.runtime.auth.lock() {
        Ok(auth) => auth,
        Err(_) => return fail_stage(receipt, "clone_revoked", tmp),
    };
    if let Err(error) = check_admission(s, binding, source, token, deadline, &auth) {
        return fail_stage(receipt, error, tmp);
    }
    // This private marker is written only after confirmed termination and
    // travels with the staged repo in the single no-replace rename. It lets
    // a restarted Core confirm the exact publication without replaying Git.
    let marker = staged.join(".git").join(MARKER);
    let marker_ok = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(marker)
        .and_then(|mut file| {
            file.write_all(receipt.nonce.as_bytes())
                .and_then(|()| file.sync_all())
        })
        .is_ok();
    if !marker_ok {
        failed(receipt, "clone_receipt_unavailable");
    } else if let Err(error) = check_admission(s, binding, source, token, deadline, &auth) {
        return fail_stage(receipt, error, tmp);
    } else if fence
        .with_current(s, || {
            crate::filebrowser::local_ops::rename_no_replace(&staged, &binding.target)
                .map_err(|_| "git_clone_failed".into())
        })
        .is_err()
    {
        failed(
            receipt,
            if binding.target.symlink_metadata().is_ok() {
                "workspace_already_exists"
            } else {
                "git_clone_failed"
            },
        );
    } else {
        receipt.terminal("succeeded", None, false);
    }
    receipt.cleanup_pending = tmp.close().is_err();
}

fn marker_matches(target: &Path, nonce: &str) -> bool {
    // No Git execution or arbitrary reads during reconciliation. Bound the
    // plain file and reject a linked/reparse-point .git directory or marker.
    if nonce.is_empty() {
        return false;
    }
    let git = target.join(".git");
    let marker = git.join(MARKER);
    let Ok(meta) = git.symlink_metadata() else {
        return false;
    };
    if !meta.is_dir()
        || meta.file_type().is_symlink()
        || git.canonicalize().ok().as_ref() != Some(&git)
    {
        return false;
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(0x0020_0000 | 0x0800_0000);
    }
    let Ok(file) = opts.open(&marker) else {
        return false;
    };
    let Ok(meta) = file.metadata() else {
        return false;
    };
    if !meta.is_file()
        || meta.len() != nonce.len() as u64
        || marker.canonicalize().ok().as_ref() != Some(&marker)
    {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return false;
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    let mut value = Vec::new();
    file.take(nonce.len() as u64 + 1)
        .read_to_end(&mut value)
        .is_ok()
        && value == nonce.as_bytes()
}

/// Called under the device lock. A missing active owner is an unknown
/// outcome, not evidence that Git never started or that retry is safe.
pub(super) fn status(
    s: &Service,
    device: &str,
    epoch: i64,
    target: &Path,
    operation: Option<&str>,
    cancel: bool,
) -> Result<Value, ApiError> {
    if cancel && operation.is_none() {
        return Err("invalid_clone_operation".into());
    }
    let mut binding = Binding::new(s, device.to_owned(), epoch, target.to_path_buf())?;
    let operation = operation.map(|raw| id_or_new(Some(raw))).transpose()?;
    let mut record = read_receipt(s, &binding, operation.as_deref())?;
    if record.is_none() {
        if let Some(id) = operation.as_deref() {
            if let Some(prior) = prior_binding(s, &binding, id)? {
                binding = prior;
                record = read_receipt(s, &binding, Some(id))?;
            }
        }
    }
    let Some((id, _, state, mut receipt)) = record else {
        // A missing exact durable intent can be retired only when there is no
        // unresolved intent on this destination (including another epoch or
        // device). Never disclose a peer receipt or release an unknown fence.
        let unresolved_target = s.core.state().core.orchestration.service().with_store(|store| {
            store.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM idempotency_keys WHERE command=?1 AND entity_ref=?2 AND state='in_flight')",
                params![COMMAND, binding.target_hash], |r| r.get::<_,bool>(0),
            ).map_err(|e|e.to_string())
        }).map_err(|_| "clone_receipt_unavailable")?;
        return Ok(json!({"action":"cloneJob","operationId":operation,
            "status":if unresolved_target {"unknown"} else {"idle"},
            "targetDir":target,"destinationExists":target.symlink_metadata().is_ok()}));
    };
    if state == "in_flight" {
        let active = s
            .runtime
            .clone_jobs
            .0
            .lock()
            .map_err(|_| "clone_receipt_unavailable")?;
        if let Some(token) = active.get(&receipt.nonce) {
            if cancel {
                token.cancel();
            }
            if token.is_cancelled() {
                receipt.status = "cancelling".into();
            }
        } else {
            // Worker may have committed between the first DB read and
            // releasing its active entry. Observe that receipt before trying
            // to reconcile an interrupted operation.
            if let Some((_, _, latest_state, latest)) = read_receipt(s, &binding, Some(&id))? {
                receipt = latest;
                if latest_state == "in_flight" {
                    if marker_matches(target, &receipt.nonce) {
                        receipt.terminal("succeeded", None, true);
                        store_terminal(s, &binding, &id, &receipt)?;
                    } else {
                        receipt.terminal("unknown", Some("clone_outcome_unresolved"), true);
                    }
                }
            } else {
                return Err("clone_receipt_unavailable".into());
            }
        }
    }
    let mut value = receipt.value(&id, target);
    value["destinationExists"] = json!(target.symlink_metadata().is_ok());
    Ok(value)
}

#[cfg(test)]
#[path = "orchestration_clone_tests.rs"]
mod tests;
