//! Optional, one-shot public inputs for offline ACP v2. The native picker
//! selects one inline document or an independently pinned snapshot.
//! No original workspace path or handle is delivered to the worker.
mod context;
pub(in crate::orchestration) use context::{Evidence, Original};
#[cfg(test)]
mod lineage_tests;
mod release;
mod source;
#[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
pub(in crate::orchestration) mod turn;
mod workspace;
#[cfg(windows)]
use taomni_agent_isolation::text::Revocation as SnapshotRevocation;
use workspace::Material;
#[cfg(any(target_os = "macos", target_os = "linux", all(test, not(windows))))]
pub(super) use workspace::SnapshotRevocation;
#[cfg(test)]
mod tests;

use super::{
    acp_peer::Pin,
    contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError},
    domain_auth,
    service::OrchestrationService,
    store::{OrchestrationStore, now_ms},
};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use source::Source;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
};
use uuid::Uuid;

pub(super) use release::{Attachment, WorkspacePrelude, prepare};
type Result<T> = std::result::Result<T, OrchestrationError>;
const TTL_MS: i64 = 120_000;
const COMMAND: &str = "orchestration_acp_document";
const MAX_PENDING: usize = 32;

fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.acpDocumentDenied",
    )
}

fn stale() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::PreviewStale,
        false,
        "orch.error.acpDocumentChanged",
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    generation: String,
    run_id: String,
    task_id: String,
    peer_ref: String,
    #[serde(default)]
    dismiss: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Confirmation {
    review: String,
    digest: String,
    confirmed: bool,
    #[serde(default)]
    entries: Option<Vec<workspace::Consent>>,
}

#[derive(Clone, PartialEq, Eq)]
struct Plan {
    run: String,
    task: String,
    generation: String,
    peer: String,
    root: PathBuf,
    base: String,
    commit: String,
    objective: [u8; 32],
}

impl Plan {
    fn read(
        s: &OrchestrationStore,
        pin: &Pin,
        run: &str,
        task: &str,
        planned: bool,
    ) -> Result<Self> {
        if !pin.text_only()
            || run.is_empty()
            || task.is_empty()
            || run.len() > 128
            || task.len() > 128
        {
            return Err(denied());
        }
        let peer = pin.binding();
        let (project,root,base,commit,objective): (String,String,String,String,String) = s.conn.query_row(
            "SELECT r.project_id,r.pinned_repo_root,r.base_ref,r.pinned_base_commit,r.objective
             FROM runs r JOIN tasks t ON t.run_id=r.id
             WHERE r.id=?1 AND t.id=?2 AND r.coordinator_principal='desktop-human'
               AND r.state='active' AND r.lead_agent='acp-v2' AND t.agent_id=r.lead_agent
               AND t.parent_task_id IS NULL AND t.role='worker'
               AND json_extract(t.spec_json,'$.phase')='analyze'
               AND json_extract(t.spec_json,'$.acpPeerRef')=?3
               AND json_extract(t.spec_json,'$.planOnly')=?4
               AND json_type(t.spec_json,'$.modelId') IS NULL
               AND json_extract(t.spec_json,'$.pinnedBaseCommit')=r.pinned_base_commit
               AND json_extract(t.spec_json,'$.objective')=r.objective
               AND json_extract(t.spec_json,'$.projectId')=r.project_id
               AND json_extract(t.spec_json,'$.baseRef')=r.base_ref
               AND json_array_length(t.requested_scope_json)=1
               AND json_extract(t.requested_scope_json,'$[0]')='worktree:read'
               AND (?4=0 OR (t.state IN ('pending','ready') AND t.active_dispatch_id IS NULL
                    AND t.attempt_count=0 AND json_type(t.spec_json,'$.approvedAtMs') IS NULL))
               AND NOT EXISTS(SELECT 1 FROM tasks other WHERE other.run_id=r.id AND other.id!=t.id)",
            params![run,task,peer,planned],
            |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))
        ).map_err(|_| denied())?;
        let root = PathBuf::from(root);
        if !matches!(commit.len(), 40 | 64)
            || !commit.bytes().all(|c| c.is_ascii_hexdigit())
            || source::normalized(Path::new(&project))? != source::normalized(&root)?
        {
            return Err(denied());
        }
        Ok(Self {
            run: run.into(),
            task: task.into(),
            generation: s.generation().into(),
            peer,
            root,
            base,
            commit,
            objective: Sha256::digest(objective.as_bytes()).into(),
        })
    }
}

#[derive(Clone)]
struct Review {
    plan: Plan,
    source: Material,
    epoch: u64,
    issued: i64,
    since: std::time::Instant,
}

impl Review {
    fn current(&self, now: i64, epoch: u64) -> bool {
        self.epoch == epoch
            && self.since.elapsed().as_millis() < TTL_MS as u128
            && (self.issued..self.issued.saturating_add(TTL_MS)).contains(&now)
    }
}

#[derive(Default)]
pub(super) struct Reviews {
    #[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
    turns: turn::Slots,
    pending: Mutex<BTreeMap<String, Review>>,
    #[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
    published: Mutex<Vec<std::sync::Weak<SnapshotRevocation>>>,
    picking: std::sync::atomic::AtomicBool,
}

impl Reviews {
    pub(super) fn revoke(&self) {
        #[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
        {
            self.turns.revoke();
            self.stop_snapshots();
        }
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    fn lookup(&self, id: &str, epoch: u64, now: i64) -> Result<Review> {
        let mut slots = self.pending.lock().map_err(|_| denied())?;
        // A delayed writer for an older Vault epoch must never evict an
        // unrelated selection created after the owner unlocked again.
        slots.retain(|_, review| review.epoch != epoch || review.current(now, epoch));
        slots
            .get(id)
            .filter(|review| review.epoch == epoch)
            .cloned()
            .ok_or_else(stale)
    }
}

fn target(
    owner: &OrchestrationService,
    label: &str,
    req: &Request,
    pin: &Pin,
    epoch: u64,
) -> Result<Plan> {
    if label != "main"
        || !owner.is_primary_writer()
        || owner.generation() != req.generation
        || req.peer_ref != pin.binding()
        || owner.capture_request_epoch(COMMAND)? != epoch
    {
        return Err(denied());
    }
    let s = owner.store_guard()?;
    Plan::read(&s, pin, &req.run_id, &req.task_id, true)
}

fn preview(
    owner: &OrchestrationService,
    label: &str,
    req: Request,
    pin: Pin,
    choose: impl FnOnce(&Path) -> Result<Option<PathBuf>>,
) -> Result<Value> {
    if pin.workspace_snapshot() {
        return Err(denied());
    }
    preview_files(owner, label, req, pin, |root| {
        choose(root).map(|single| single.map(|p| vec![p]))
    })
}

fn preview_files(
    owner: &OrchestrationService,
    label: &str,
    req: Request,
    pin: Pin,
    choose: impl FnOnce(&Path) -> Result<Option<Vec<PathBuf>>>,
) -> Result<Value> {
    use std::sync::atomic::Ordering;
    let epoch = owner.capture_request_epoch(COMMAND)?;
    let plan = target(owner, label, &req, &pin, epoch)?;
    if let Some(ticket) = &req.dismiss {
        let id = reference(ticket);
        let s = owner.store_guard()?;
        if ticket.len() != 36 || plan != Plan::read(&s, &pin, &req.run_id, &req.task_id, true)? {
            return Err(stale());
        }
        let _gate = owner.authority_guard(COMMAND, epoch)?;
        let mut entries = owner.acp_documents.pending.lock().map_err(|_| denied())?;
        if entries
            .get(&id)
            .is_some_and(|item| item.plan != plan || item.epoch != epoch)
        {
            return Err(stale());
        }
        entries.remove(&id);
        return Ok(json!({"dismissed":true}));
    }
    let profile = owner.data_dir().ok_or_else(denied)?;
    source::validate_root(&plan.root, profile)?;
    let reviews = &owner.acp_documents;
    if reviews.picking.swap(true, Ordering::AcqRel) {
        return Err(denied());
    }
    let _dialog = scopeguard::guard(&reviews.picking, |f| f.store(false, Ordering::Release));
    // Do not hold a writer, Vault guard or review lock across a native dialog.
    let Some(paths) = choose(&plan.root)? else {
        return Ok(Value::Null);
    };
    if target(owner, label, &req, &pin, epoch)? != plan {
        return Err(stale());
    }
    let (source, fields) =
        Material::capture(&plan.root, profile, &paths, epoch, pin.workspace_snapshot())?;
    let issued = now_ms();
    let review = Uuid::new_v4().to_string();
    let mut receipt = json!({"generation":req.generation,"runId":plan.run,"taskId":plan.task,"peerRef":plan.peer,
        "review":review,"issuedAtMs":issued,"expiresAtMs":issued+TTL_MS});
    let Value::Object(fields) = fields else {
        return Err(denied());
    };
    receipt.as_object_mut().ok_or_else(denied)?.extend(fields);
    let s = owner.store_guard()?;
    if Plan::read(&s, &pin, &plan.run, &plan.task, true)? != plan {
        return Err(stale());
    }
    let _gate = owner.authority_guard(COMMAND, epoch)?;
    let mut slots = reviews.pending.lock().map_err(|_| denied())?;
    slots.retain(|_, prior| prior.current(issued, epoch) && prior.plan.task != plan.task);
    if slots.len() >= MAX_PENDING {
        return Err(denied());
    }
    slots.insert(
        reference(&review),
        Review {
            plan,
            source,
            epoch,
            issued,
            since: std::time::Instant::now(),
        },
    );
    Ok(receipt)
}

pub(crate) fn choose(
    owner: &OrchestrationService,
    window: tauri::WebviewWindow,
    req: Request,
) -> Result<Value> {
    use tauri_plugin_dialog::DialogExt;
    if !cfg!(any(windows, target_os = "macos", target_os = "linux")) || window.label() != "main" {
        return Err(denied());
    }
    let pin = Pin::configured()?;
    if pin.workspace_snapshot() {
        if pin.linux_workspace() && !cfg!(target_os = "linux")
            || pin.mac_workspace() && !cfg!(target_os = "macos")
            || pin.windows_workspace() && !cfg!(all(windows, target_arch = "x86_64"))
        {
            return Err(denied());
        }
        return preview_files(owner, window.label(), req, pin.clone(), |root| {
            let chosen = window
                .dialog()
                .file()
                .set_parent(&window)
                .set_directory(root)
                .add_filter("UTF-8", source::TYPES)
                .blocking_pick_files();
            if Pin::configured()? != pin {
                return Err(stale());
            }
            chosen
                .map(|files| {
                    files
                        .into_iter()
                        .map(|f| f.into_path().map_err(|_| denied()))
                        .collect::<Result<Vec<_>>>()
                })
                .transpose()
        });
    }
    preview(owner, window.label(), req, pin, |root| {
        window
            .dialog()
            .file()
            .set_parent(&window)
            .set_directory(root)
            .add_filter("UTF-8", source::TYPES)
            .blocking_pick_file()
            .map(|f| f.into_path().map_err(|_| denied()))
            .transpose()
    })
}

pub(super) use workspace::receipt;

fn reference(id: &str) -> String {
    hex::encode(Sha256::digest(id.as_bytes()))
}

fn key(task: &str) -> String {
    format!("acp.text.plan.v1.document.{task}")
}

// Both this digest and the text-plan proof which binds it are removed from
// backups. No selected name, document, or reusable review ticket is stored.
pub(super) fn bound(s: &OrchestrationStore, task: &str) -> Result<Option<String>> {
    let raw: Option<String> = s
        .conn
        .query_row(
            "SELECT value_json FROM settings WHERE key=?1",
            [key(task)],
            |r| r.get(0),
        )
        .optional()
        .map_err(|_| stale())?;
    raw.map(|v| {
        serde_json::from_str::<String>(&v)
            .ok()
            .filter(|id| id.len() == 64 && id.bytes().all(|c| c.is_ascii_hexdigit()))
            .ok_or_else(stale)
    })
    .transpose()
}

pub(super) fn approve(
    s: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    req: &super::contract::OrchestrationRequest,
    host: &super::dispatch_cmd::DispatchHostContext,
    now: i64,
) -> Result<()> {
    let Some(value) = req.params.get("acpDocumentReview") else {
        return Ok(());
    };
    if !cfg!(any(windows, target_os = "macos", target_os = "linux"))
        || host.vault_locked
        || req.params["decision"] != "approve"
        || req.params["approvedScope"] != json!(["worktree:read"])
        || !domain_auth::is_desktop_human(principal)
        || principal.channel != "desktop:main"
    {
        return Err(denied());
    }
    let pin = Pin::configured()?;
    if req.params["acpPeerRef"] != pin.binding()
        || pin.workspace_snapshot()
            && (principal.audience != "taomni.orchestration.desktop"
                || principal.device_id.as_deref() != Some("local-desktop")
                || req.params["expectedProjectId"].as_str().is_none()
                || req.params["expectedBaseRef"].as_str().is_none())
    {
        return Err(stale());
    }
    host.acp_documents.authorize(
        s,
        &pin,
        req.params["runId"].as_str().ok_or_else(denied)?,
        host.data_dir.as_deref().ok_or_else(denied)?,
        host.vault_epoch,
        value,
        now,
    )
}

impl Reviews {
    fn authorize(
        &self,
        s: &OrchestrationStore,
        pin: &Pin,
        run: &str,
        profile: &Path,
        epoch: u64,
        confirmation: &Value,
        now: i64,
    ) -> Result<()> {
        let c: Confirmation = serde_json::from_value(confirmation.clone()).map_err(|_| denied())?;
        if s.conn.is_autocommit() || !c.confirmed || c.review.len() != 36 {
            return Err(denied());
        }
        let id = reference(&c.review);
        let item = self.lookup(&id, epoch, now)?;
        let plan = Plan::read(s, pin, run, &item.plan.task, true)?;
        if item.plan != plan
            || confirmation.get("entries").is_some() != pin.workspace_snapshot()
            || !item.source.consent(&c, pin.workspace_snapshot())
        {
            return Err(stale());
        }
        item.source.verify(&plan.root, profile, epoch)?;
        if !item.current(now_ms(), epoch) {
            return Err(stale());
        }
        s.conn
            .execute(
                "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)",
                params![key(&plan.task), json!(id).to_string(), now],
            )
            .map_err(|_| stale())?;
        Ok(())
    }
}

#[cfg(all(test, any(windows, target_os = "macos", target_os = "linux")))]
mod hosted;
#[cfg(all(test, any(windows, target_os = "macos", target_os = "linux")))]
pub(super) use hosted::hosted_preview;

/// Do not release a suspended Windows worker or start the signed helper if
/// an approved attachment has expired, already been attempted, or changed.
/// Do not apply this to an established session after the file was consumed.
#[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
pub(super) fn before_start(
    owner: &OrchestrationService,
    epoch: u64,
    pin: &Pin,
    run: &str,
    task: &str,
    dispatch: &str,
) -> Result<()> {
    let item = {
        let s = owner.store_guard()?;
        pin.verify_text_plan(&s, task, "acp-v2")?;
        let Some(id) = bound(&s, task)? else {
            return Ok(());
        };
        let review = owner.acp_documents.lookup(&id, epoch, now_ms())?;
        if review.plan!=Plan::read(&s,pin,run,task,false)?
            || !s.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM dispatches WHERE task_id=?1 AND id=?2
                 AND attempt_seq=1 AND fenced_at IS NULL AND slot_held=1 AND state IN ('starting','active'))
                 AND NOT EXISTS(SELECT 1 FROM settings WHERE key=?3)",
                params![task,dispatch,format!("acp.text.plan.v1.released.{task}")],
                |r|r.get::<_,bool>(0)).map_err(|_|stale())? {
            return Err(stale());
        }
        review
    };
    item.source
        .verify(&item.plan.root, owner.data_dir().ok_or_else(denied)?, epoch)?;
    if owner.capture_request_epoch(COMMAND)? != epoch || !item.current(now_ms(), epoch) {
        return Err(stale());
    }
    Ok(())
}
