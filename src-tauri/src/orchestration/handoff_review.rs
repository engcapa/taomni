//! Owner-only preview of compact task facts. Neither a task title nor its
//! output, a prompt, a branch name or an error string can enter the mailbox.
use super::*;
use crate::orchestration::{
    contract::{AuthenticatedPrincipal, OrchestrationRequest},
    dispatch_cmd::DispatchHostContext,
    worker_sessions::diagnosis::Evidence,
};
use std::collections::BTreeSet;

type Result<T> = std::result::Result<T, OrchestrationError>;
const TTL: i64 = 120_000;
const LIMIT: usize = 256;

fn denied() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::Unauthorized, false, "orch.error.roleDenied")
}

// Keep personal, credential and unknown action families outside the code
// handoff route, even if the caller requests only a timing category.
pub(in crate::orchestration) const SOURCE: &str = "
    json_type(t.requested_scope_json)='array' AND NOT EXISTS(
        SELECT 1 FROM json_each(t.requested_scope_json) a WHERE a.type<>'text' OR NOT (
            a.value IN ('worktree:read','worktree:write','worktree:exec','model.request')
            OR substr(a.value,1,instr(a.value,'.')-1) IN
               ('db','hbase','redis','git','storage','fs','sftp','ssh','tunnel','terminal','workspace')
        )
    )";

// Share this one predicate between the list projection and both writer
// checks. The aliases refer to a task (t) and its selected dispatch (d).
pub(in crate::orchestration) const RECIPIENT: &str = "
    t.role='worker' AND t.parent_task_id IS NULL
    AND t.agent_id IN ('Codex','Claude Code','ACP · Gemini')
    AND json_type(t.requested_scope_json)='array'
    AND NOT EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) a WHERE
        a.type<>'text' OR a.value NOT IN ('worktree:read','worktree:write','worktree:exec','model.request'))
    AND json_type(t.spec_json,'$.cancelledBy') IS NULL
    AND COALESCE(json_extract(t.spec_json,'$.planOnly'),0)=0
    AND NOT EXISTS(SELECT 1 FROM mailboxes m WHERE m.id=t.id AND (
        m.run_id<>t.run_id OR m.owner_id<>t.id OR m.address_kind<>'direct' OR m.consumer_generation<1))
    AND NOT EXISTS(SELECT 1 FROM worktrees w WHERE w.task_id=t.id AND w.quarantined=1)
    AND NOT EXISTS(SELECT 1 FROM effects e WHERE e.task_id=t.id AND e.state='unknown')
    AND ((t.state='running' AND d.state='active' AND d.submission='accepted'
          AND d.task_id=t.id AND d.agent_id=t.agent_id AND d.environment_id='local'
          AND d.slot_held=1 AND d.epoch>0 AND d.fenced_at IS NULL)
      OR (t.state='ready' AND t.active_dispatch_id IS NULL AND t.attempt_count=0
          AND NOT EXISTS(SELECT 1 FROM dispatches d2 WHERE d2.task_id=t.id)))";

fn invalid() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidParams")
}

fn changed() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::PreviewStale, false, "orch.error.previewStale")
}

fn digest(value: Value) -> String {
    hex::encode(Sha256::digest(value.to_string().as_bytes()))
}

#[derive(Clone, Copy)]
pub(super) struct Owner<'a> {
    pub(super) instance: &'a str,
    pub(super) vault: u64,
    pub(super) diagnostic_read: Option<&'a Evidence>,
}

impl<'a> Owner<'a> {
    fn current(actor: &AuthenticatedPrincipal, host: &'a DispatchHostContext) -> Result<Self> {
        if actor != &AuthenticatedPrincipal::desktop_human("main", actor.authenticated_at_ms)
            || host.vault_locked
            || host.instance_id.is_empty()
        {
            return Err(denied());
        }
        Ok(Self {
            instance: &host.instance_id,
            vault: host.vault_epoch,
            diagnostic_read: host.diagnostic_read.as_ref(),
        })
    }

    fn reference(self, store: &OrchestrationStore, subject: &str) -> String {
        digest(json!([
            "taomni.handoff.owner.v1",
            self.instance,
            self.vault,
            store.generation(),
            subject
        ]))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Field {
    Operation,
    DurationBucket,
    ErrorCategory,
    TaskState,
    ReadIssue,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Selection {
    run_id: String,
    source_task_id: String,
    source_revision: String,
    target_thread: String,
    target_revision: String,
    target_dispatch: String,
    purpose: String,
    fields: Vec<Field>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Decision {
    handoff_id: String,
    target_thread: String,
    preview_hash: String,
    run_id: String,
    delivery_mode: String,
}

struct Facts {
    scope: Vec<String>,
    elapsed: i64,
    failure: Option<String>,
    state: String,
}

impl Facts {
    fn item(&self, field: Field, diagnostic: Option<&Evidence>) -> Result<HandoffItem> {
        let (name, content) = match field {
            Field::Operation => ("operation", self.operation()),
            Field::DurationBucket => (
                "durationBucket",
                match self.elapsed {
                    0..=59_999 => "underMinute",
                    60_000..=599_999 => "oneToTenMinutes",
                    600_000..=3_599_999 => "tenToSixtyMinutes",
                    _ => "hourOrLonger",
                },
            ),
            Field::ErrorCategory => (
                "errorCategory",
                match self.failure.as_deref() {
                    None => "noneRecorded",
                    Some("EFFECT_UNKNOWN" | "EXIT_UNVERIFIED" | "WORKER_LOST") => "uncertain",
                    Some("TIMEOUT" | "WORKER_TIMEOUT" | "DEADLINE_EXCEEDED") => "timeout",
                    Some("POLICY_DENIED" | "PERMISSION_DENIED" | "CAPABILITY_DENIED") => "denied",
                    Some("BUDGET_EXCEEDED" | "RATE_LIMITED") => "limit",
                    Some(_) => "unclassified",
                },
            ),
            Field::TaskState => ("taskState", self.state.as_str()),
            Field::ReadIssue => ("readIssue", diagnostic.ok_or_else(changed)?.code),
        };
        Ok(HandoffItem {
            item_id: name.into(),
            kind: if field == Field::ReadIssue {
                "read_receipt"
            } else {
                "task_fact"
            }
            .into(),
            label: SensitivityLabel::Internal,
            content: content.into(),
            priority: 1,
        })
    }

    fn operation(&self) -> &'static str {
        let mut kinds = BTreeSet::new();
        for scope in &self.scope {
            match scope.as_str() {
                "worktree:read" => continue,
                "worktree:write" => kinds.insert("workspaceChange"),
                "model.request" => kinds.insert("modelRequest"),
                _ => kinds.insert(match scope.split_once('.').map(|(prefix, _)| prefix) {
                    Some("db" | "redis" | "hbase") => "database",
                    Some("storage" | "sftp" | "fs") => "files",
                    Some("git") => "revisionControl",
                    Some("terminal" | "tunnel" | "ssh") => "connection",
                    _ => "other",
                }),
            };
        }
        match kinds.len() {
            0 if self.scope.iter().any(|s| s == "worktree:read") => "workspaceRead",
            1 => kinds.into_iter().next().unwrap_or("other"),
            _ => "other",
        }
    }
}

struct Extract {
    source_revision: u64,
    items: Vec<HandoffItem>,
    proof: Value,
}

impl Selection {
    fn extract(
        &self,
        store: &OrchestrationStore,
        owner: Owner<'_>,
        subject: &str,
        created: i64,
        now: i64,
    ) -> Result<Extract> {
        let mut expires = created.checked_add(TTL).ok_or_else(changed)?;
        if !(created..expires).contains(&now)
            || created <= 0
            || self.source_task_id == self.target_thread
            || !matches!(self.purpose.as_str(), "diagnose" | "review")
            || !(1..=5).contains(&self.fields.len())
            || self.fields.windows(2).any(|w| w[0] >= w[1])
        {
            return Err(changed());
        }
        let (revision, scope, start, end, state, failure) = store.conn.query_row(
            &format!("SELECT t.revision,t.requested_scope_json,t.created_at,t.updated_at,t.state,t.failure_reason
             FROM tasks t JOIN runs r ON r.id=t.run_id
             WHERE t.id=?1 AND t.run_id=?2 AND r.state='active' AND ({SOURCE})"),
            params![self.source_task_id,self.run_id], |r| Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,
                r.get::<_,i64>(2)?,r.get::<_,i64>(3)?,r.get::<_,String>(4)?,r.get::<_,Option<String>>(5)?)))
            .map_err(|_|changed())?;
        if revision <= 0
            || revision.to_string() != self.source_revision
            || start < 0
            || end < start
            || end > now
            || !matches!(
                state.as_str(),
                "pending"
                    | "ready"
                    | "running"
                    | "waiting_input"
                    | "blocked_dependency"
                    | "completed"
                    | "failed"
                    | "circuit_broken"
                    | "cancelled"
            )
        {
            return Err(changed());
        }
        let facts = Facts {
            scope: serde_json::from_str(&scope).map_err(|_| changed())?,
            elapsed: end - start,
            state,
            failure,
        };
        let sql = format!(
            "SELECT t.agent_id,t.revision,COALESCE(d.id,'new'),COALESCE(d.epoch,0),
                    COALESCE((SELECT consumer_generation FROM mailboxes WHERE id=t.id),1)
             FROM tasks t LEFT JOIN dispatches d ON d.id=t.active_dispatch_id
             WHERE t.id=?1 AND t.run_id=?2 AND ({RECIPIENT})"
        );
        let (agent, target_revision, dispatch, epoch, consumer) = store
            .conn
            .query_row(&sql, params![self.target_thread, self.run_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                ))
            })
            .map_err(|_| changed())?;
        if consumer <= 0
            || target_revision <= 0
            || target_revision.to_string() != self.target_revision
            || dispatch != self.target_dispatch
        {
            return Err(changed());
        }
        let diagnostic = if self.fields.contains(&Field::ReadIssue) {
            let read = owner.diagnostic_read.ok_or_else(changed)?;
            if self.purpose != "diagnose"
                || read.task != self.source_task_id
                || read.run != self.run_id
                || read.revision != revision
                || facts.state != "running"
                || now >= read.expires
                || read.source["finishedAtMs"]
                    .as_i64()
                    .is_none_or(|v| v > created)
            {
                return Err(changed());
            }
            expires = expires.min(read.expires);
            Some(read)
        } else {
            None
        };
        let items = self
            .fields
            .iter()
            .map(|field| facts.item(*field, diagnostic))
            .collect::<Result<Vec<_>>>()?;
        let mut proof = json!({"owner":owner.reference(store,subject),"selection":self,"targetAgent":agent,
            "sourceState":facts.state,"sourceUpdatedAt":end,
            "targetEpoch":epoch.to_string(),"consumer":consumer.to_string(),"createdAtMs":created,"expiresAtMs":expires});
        if let Some(read) = diagnostic {
            proof["sourceRead"] = read.source.clone();
        }
        Ok(Extract {
            source_revision: u64::try_from(revision).map_err(|_| changed())?,
            items,
            proof,
        })
    }
}

pub(super) fn prepare(
    store: &mut OrchestrationStore,
    owner: Owner<'_>,
    subject: &str,
    params: &Value,
    now: i64,
) -> Result<Value> {
    let selection: Selection = serde_json::from_value(params.clone()).map_err(|_| invalid())?;
    let data = selection.extract(store, owner, subject, now, now)?;
    let pending:bool=store.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM handoffs WHERE source_task_id=?1 AND delivery_state='pending')",
        [&selection.source_task_id],|row|row.get(0),
    ).map_err(|_|changed())?;
    if pending {
        return Err(OrchestrationError::new(
            ErrorCode::EffectUnknown,
            false,
            "orch.error.handoffDeliveryPending",
        ));
    }
    // The wire command runs under the existing single writer transaction.
    // A fresh preview of this source replaces every earlier unconfirmed one.
    store
        .conn
        .execute(
            "UPDATE handoffs SET delivery_state='rejected',updated_at=?2
         WHERE source_task_id=?1 AND delivery_state='awaiting_confirmation'",
            params![selection.source_task_id, now],
        )
        .map_err(|_| changed())?;
    let preview = store.prepare_stored_handoff(
        &selection.source_task_id,
        data.source_revision,
        &selection.target_thread,
        &data.items,
        SensitivityLabel::Internal,
        LIMIT,
        &EphemeralSecretFilter::new(1, vec![]),
        now,
        Some(&data.proof),
    )?;
    if preview.selected_items != data.items || !preview.omitted_ranges.is_empty() {
        return Err(changed());
    }
    let mut view = serde_json::to_value(&preview).map_err(|_| changed())?;
    if let Some(source) = data.proof.get("sourceRead") {
        view["sourceRead"] = source.clone();
    }
    view["selection"] = json!(selection);
    view["targetAgent"] = data.proof["targetAgent"].clone();
    view["expiresAtMs"] = data.proof["expiresAtMs"].clone();
    Ok(view)
}

pub(super) fn recheck(
    store: &OrchestrationStore,
    owner: Owner<'_>,
    subject: &str,
    run: &str,
    id: &str,
    source: &str,
    revision: i64,
    target: &str,
    payload: &Value,
    created: i64,
    now: i64,
) -> Result<()> {
    let selection: Selection =
        serde_json::from_value(payload["review"]["selection"].clone()).map_err(|_| changed())?;
    if selection.run_id != run
        || selection.source_task_id != source
        || selection.target_thread != target
    {
        return Err(changed());
    }
    let live = selection.extract(store, owner, subject, created, now)?;
    let signed = compute_handoff_hash(
        id,
        source,
        live.source_revision,
        target,
        &live.items,
        Some(&live.proof),
    );
    let expected = json!({"selectedItems":live.items,"review":live.proof,"previewHash":signed});
    if revision <= 0 || live.source_revision != revision as u64 || &expected != payload {
        return Err(changed());
    }
    Ok(())
}

pub(in crate::orchestration) fn dispatch(
    store: &mut OrchestrationStore,
    actor: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    host: &DispatchHostContext,
    now: i64,
) -> Result<(u64, Value, Option<&'static str>, String)> {
    let owner = Owner::current(actor, host)?;
    match req.command.as_str() {
        "handoff.prepare" => {
            let preview = prepare(store, owner, &actor.subject, &req.params, now)?;
            let id = preview["handoffId"]
                .as_str()
                .ok_or_else(changed)?
                .to_owned();
            Ok((
                store.watermark_seq().map_err(|_| changed())?,
                preview,
                Some("confirm_handoff"),
                id,
            ))
        }
        "handoff.confirm" => {
            let input: Decision =
                serde_json::from_value(req.params.clone()).map_err(|_| invalid())?;
            if !matches!(input.delivery_mode.as_str(), "native" | "revoke") {
                return Err(denied());
            }
            let (state, delivery, seq) = store.confirm_and_deliver_handoff(
                actor.role,
                &actor.subject,
                &input.handoff_id,
                &input.target_thread,
                &input.preview_hash,
                &input.delivery_mode,
                &input.run_id,
                now,
                owner,
            )?;
            Ok((
                seq,
                json!({"handoffId":input.handoff_id,"deliveryState":state,
                "deliveryId":delivery}),
                None,
                input.handoff_id,
            ))
        }
        _ => Err(denied()),
    }
}

#[cfg(test)]
pub(in crate::orchestration) fn selected(
    store: &OrchestrationStore,
    run: &str,
    source: &str,
    target: &str,
) -> Value {
    let current = |id: &str| {
        store
            .conn
            .query_row(
                "SELECT revision,COALESCE(active_dispatch_id,'new') FROM tasks WHERE id=?1",
                [id],
                |row| Ok((row.get::<_, i64>(0)?.to_string(), row.get::<_, String>(1)?)),
            )
            .unwrap()
    };
    let (source_revision, _) = current(source);
    let (target_revision, target_dispatch) = current(target);
    json!({"sourceTaskId":source,"sourceRevision":source_revision,"targetThread":target,
        "targetDispatch":target_dispatch,"targetRevision":target_revision,"runId":run,
        "purpose":"diagnose","fields":["operation","durationBucket","errorCategory"]})
}

#[cfg(test)]
pub(in crate::orchestration) fn from_service(
    svc: &crate::orchestration::service::OrchestrationService,
    run: &str,
    source: &str,
    target: &str,
) -> Value {
    let store = svc.store_guard().unwrap();
    selected(&store, run, source, target)
}

#[cfg(test)]
#[path = "handoff_review_tests.rs"]
mod tests;
