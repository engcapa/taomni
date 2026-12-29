//! Persist a scoped fingerprint with the original provider approval. No
//! prompt acknowledgement, native request payload or plaintext session
//! identifier is inferred or stored by this bridge.
use super::*;
#[path = "resident_turn_origin.rs"]
mod turn_origin;
use crate::orchestration::approval::compute_preview_hash;
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Phase {
    Waiting,
    Writing,
    Written,
    Unknown,
    Blocked,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Link {
    pub generation: String,
    pub origin: String,
    pub phase: Phase,
    pub recovered: bool,
    pub decision: Option<i64>,
    pub at: i64,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Envelope {
    command: String,
    target_id: String,
    args_hash: String,
    #[serde(default)]
    pub acp_resident: Option<Link>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_resident: Option<Link>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude_resident: Option<Link>,
}

fn hash(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

impl Envelope {
    fn parse(raw: &str) -> Result<Self> {
        serde_json::from_str(raw).map_err(|_| stale())
    }
    fn link(&self) -> Result<&Link> {
        match (
            &self.acp_resident,
            &self.codex_resident,
            &self.claude_resident,
        ) {
            (Some(v), None, None) | (None, Some(v), None) | (None, None, Some(v)) => Ok(v),
            _ => Err(stale()),
        }
    }
    fn link_mut(&mut self) -> Result<&mut Link> {
        match (
            &mut self.acp_resident,
            &mut self.codex_resident,
            &mut self.claude_resident,
        ) {
            (Some(v), None, None) | (None, Some(v), None) | (None, None, Some(v)) => Ok(v),
            _ => Err(stale()),
        }
    }
    fn validate(&self, target: &str, args: &Value) -> Result<()> {
        if self.command != format!("provider.{target}")
            || self.target_id != target
            || self.args_hash != hash(args.to_string().as_bytes())
        {
            return Err(stale());
        }
        Ok(())
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Origin {
    pub claim: ClaimedDispatch,
    pub agent: String,
    pub session: String,
    pub physical: String,
    pub accepted_turn: Option<String>,
    pub instance: String,
    pub vault: u64,
    pub cli: [u8; 32],
    pub delegate: Option<[u8; 32]>,
}

impl Origin {
    fn provider(&self) -> Result<&'static str> {
        let provider = crate::orchestration::usage_ledger::canonical_provider_instance(&self.agent);
        match (provider.as_str(), self.accepted_turn.is_some()) {
            ("acp", false) => Ok("acp"),
            ("codex", true) => Ok("codex"),
            ("claude-code", true) => Ok("claude-code"),
            _ => Err(stale()),
        }
    }
    fn fingerprint(
        &self,
        s: &OrchestrationStore,
        id: &str,
        preview: &str,
        created: i64,
        expiry: i64,
    ) -> Result<String> {
        let c = &self.claim;
        let provider = self.provider()?;
        // On the first v1 prompt there is no PromptAccepted until the
        // final response. The live request proves a waiting responder,
        // not an accepted prompt. Resident follow-ups also require the
        // previous committed native session on this dispatch.
        let context:String=s.conn.query_row(
            "SELECT json_array(d.grant_set_id,d.worktree_id,d.environment_id,t.spec_json,t.role,
                 t.requested_scope_json,r.coordinator_principal,r.project_id,r.policy_version,
                 w.id,w.worktree_path,w.repo_root,w.branch,w.base_commit,
                 (SELECT json_array(a.profile_ref,a.workspace_identity,a.context_generation,
                     a.version,a.last_confirmed_turn,a.submission,a.resume_strategy)
                  FROM sessions a WHERE a.dispatch_id=d.id))
             FROM dispatches d JOIN tasks t ON t.id=d.task_id AND t.active_dispatch_id=d.id
             JOIN runs r ON r.id=t.run_id
             LEFT JOIN worktrees w ON w.owner_dispatch_id=d.id
             WHERE d.id=?1 AND t.id=?2 AND r.id=?3 AND d.epoch=?4 AND d.attempt_seq=?5
               AND d.state='active' AND d.slot_held=1 AND d.fenced_at IS NULL AND r.state='active'
               AND d.agent_id=?6 AND t.agent_id=d.agent_id AND t.attempt_count=d.attempt_seq
               AND t.state IN ('running','waiting_input') AND d.environment_id='local'
               AND (w.id IS NULL OR (w.quarantined=0 AND w.task_id=t.id AND w.run_id=r.id))
               AND (SELECT COUNT(*) FROM worktrees WHERE owner_dispatch_id=d.id)<=1
               AND NOT EXISTS(SELECT 1 FROM sessions a WHERE a.dispatch_id=d.id AND
                 (a.id!='sess-'||d.id OR a.provider!=?8 OR a.native_session_ref IS NOT ?7
                  OR a.liveness!='live' OR a.context_generation<1 OR a.context_generation NOT IN (?4,?4-1)
                  OR a.foreground_state NOT IN ('running','idle')))
               AND (?4=1 OR EXISTS(SELECT 1 FROM sessions a WHERE a.dispatch_id=d.id
                 AND a.native_session_ref=?7 AND a.submission='accepted'))",
            params![c.dispatch_id,c.task_id,c.run_id,c.epoch,c.attempt_seq,self.agent,self.session,provider],
            |row|row.get(0),
        ).map_err(|_|stale())?;
        if self.instance.is_empty()
            || self.session.is_empty()
            || self.physical.is_empty()
            || c.epoch < 1
            || c.resumed != (c.epoch > 1)
            || created < 0
            || expiry <= created
        {
            return Err(stale());
        }
        let domain = if let Some(turn) = &self.accepted_turn {
            json!([
                if provider == "claude-code" {
                    "taomni.claude.resident.permission.v1"
                } else {
                    "taomni.codex.resident.permission.v1"
                },
                turn,
                turn_origin::accepted(s, c, provider, &self.session, turn)?
            ])
        } else {
            json!("taomni.acp.resident.permission.v1")
        };
        let data = json!([
            domain,
            s.generation(),
            self.instance,
            self.vault,
            c.run_id,
            c.task_id,
            c.dispatch_id,
            c.epoch,
            c.attempt_seq,
            self.agent,
            self.session,
            self.physical,
            self.cli,
            self.delegate,
            context,
            id,
            preview,
            created,
            expiry
        ]);
        Ok(hash(data.to_string().as_bytes()))
    }
}

fn write(
    s: &mut OrchestrationStore,
    c: &ClaimedDispatch,
    id: &str,
    prior: &str,
    binding: &Envelope,
) -> Result<String> {
    let link = binding.link()?;
    let raw = serde_json::to_string(binding).map_err(|_| stale())?;
    let updated=s.conn.execute(
        "UPDATE approvals SET action_binding_json=?1 WHERE id=?2 AND dispatch_id=?3 AND task_id=?4
         AND run_id=?5 AND action_binding_json=?6 AND request_binding=CAST(?7 AS TEXT)",
        params![raw,id,c.dispatch_id,c.task_id,c.run_id,prior,c.epoch],
    ).map_err(|_|stale())?;
    if updated != 1 {
        return Err(stale());
    }
    let event = if binding.claude_resident.is_some() {
        "dispatch.claude_resident_permission"
    } else if binding.codex_resident.is_some() {
        "dispatch.codex_resident_permission"
    } else {
        "dispatch.acp_resident_permission"
    };
    s.append_event(Some(&c.run_id),&c.dispatch_id,c.epoch,event,
        &json!({"taskId":c.task_id,"dispatchId":c.dispatch_id,"phase":link.phase,"recovered":link.recovered}),link.at)
        .map_err(|_|stale())?;
    Ok(raw)
}

pub(super) fn attach(
    s: &mut OrchestrationStore,
    origin: &Origin,
    id: &str,
    plan: &OperationPlan,
    now: i64,
) -> Result<()> {
    let (raw,created):(String,i64)=s.conn.query_row(
        "SELECT action_binding_json,created_at FROM approvals WHERE id=?1 AND state='open'
         AND version=1 AND owner_revision=1 AND preview_hash=?2 AND expires_at=?3 AND consumed_at IS NULL",
        params![id,compute_preview_hash(plan),plan.expires_at_ms],|r|Ok((r.get(0)?,r.get(1)?))
    ).map_err(|_|stale())?;
    let expiry = plan.expires_at_ms.ok_or_else(stale)?;
    let mut binding = Envelope::parse(&raw)?;
    binding.validate(&plan.target_id, &plan.canonical_args)?;
    if now >= expiry
        || binding.acp_resident.is_some()
        || binding.codex_resident.is_some()
        || binding.claude_resident.is_some()
    {
        return Err(stale());
    }
    let slot = if origin.provider()? == "claude-code" {
        let args = &plan.canonical_args;
        if args["turn"].as_str() != origin.accepted_turn.as_deref()
            || args["session"] != origin.session
            || args["requestId"].as_str().is_none_or(str::is_empty)
            || args["toolCallId"].as_str().is_none_or(str::is_empty)
            || !args["input"].is_object()
            || plan.target_id == "unknown"
            || plan.target_id.is_empty()
        {
            return Err(stale());
        }
        &mut binding.claude_resident
    } else if let Some(turn) = &origin.accepted_turn {
        if !matches!(
            plan.target_id.as_str(),
            "item/fileChange/requestApproval" | "item/commandExecution/requestApproval"
        ) || plan.canonical_args["turn"].as_str() != Some(turn.as_str())
            || plan.canonical_args["input"]["turnId"].as_str() != Some(turn.as_str())
            || plan.canonical_args["input"]["threadId"] != origin.session
        {
            return Err(stale());
        }
        &mut binding.codex_resident
    } else {
        &mut binding.acp_resident
    };
    *slot = Some(Link {
        generation: s.generation().into(),
        origin: origin.fingerprint(s, id, &compute_preview_hash(plan), created, expiry)?,
        phase: Phase::Waiting,
        recovered: false,
        decision: None,
        at: now,
    });
    write(s, &origin.claim, id, &raw, &binding).map(drop)
}

struct Decision {
    raw: String,
    version: i64,
    state: String,
    decision: String,
    owner: String,
    revision: i64,
    principal: String,
    created: i64,
    expiry: i64,
    preview: String,
    hash: String,
    consumed: Option<i64>,
}

impl Decision {
    fn get(
        s: &OrchestrationStore,
        origin: &Origin,
        id: &str,
        p: &PendingPermission,
    ) -> Result<Self> {
        let c = &origin.claim;
        s.conn.query_row(
            "SELECT action_binding_json,version,state,decision,owner_label,owner_revision,principal_ref,
                    created_at,expires_at,preview_json,preview_hash,consumed_at
             FROM approvals WHERE id=?1 AND dispatch_id=?2 AND run_id=?3 AND task_id=?4
               AND target_id=?5 AND command='provider.'||?5 AND request_binding=CAST(?6 AS TEXT)
               AND state IN ('allowed','denied') AND person_only=0",
            params![id,c.dispatch_id,c.run_id,c.task_id,p.tool_name,c.epoch],
            |row|Ok(Self{
                raw:row.get(0)?,version:row.get(1)?,state:row.get(2)?,decision:row.get(3)?,
                owner:row.get(4)?,revision:row.get(5)?,principal:row.get(6)?,created:row.get(7)?,
                expiry:row.get(8)?,preview:row.get(9)?,hash:row.get(10)?,consumed:row.get(11)?,
            })
        ).map_err(|_|stale())
    }

    fn event(
        &self,
        s: &OrchestrationStore,
        origin: &Origin,
        id: &str,
        now: i64,
    ) -> Result<(i64, bool)> {
        let mut query = s
            .conn
            .prepare(
                "SELECT seq,projection_json,created_at,revision FROM events WHERE generation=?1
             AND run_id=?2 AND entity_id=?3 AND event_type='approval.decided' ORDER BY seq LIMIT 2",
            )
            .map_err(|_| stale())?;
        let rows = query
            .query_map(params![s.generation(), origin.claim.run_id, id], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })
            .and_then(|rows| rows.collect::<rusqlite::Result<Vec<_>>>())
            .map_err(|_| stale())?;
        let [(seq, raw, at, revision)] = rows.as_slice() else {
            return Err(stale());
        };
        let data: Value = serde_json::from_str(raw).map_err(|_| stale())?;
        if *seq <= 0
            || !(self.created..=now).contains(at)
            || now >= self.expiry
            || *revision != self.version
            || self.revision.checked_add(1) != Some(self.version)
            || self.principal.is_empty()
            || self.owner.is_empty()
            || self.revision < 1
            || data["approvalId"] != id
            || data["decision"] != self.decision
            || data["state"] != self.state
        {
            return Err(stale());
        }
        let allow = match (self.state.as_str(), self.decision.as_str()) {
            ("allowed", "allow" | "allowed") => true,
            ("denied", "deny" | "denied") => false,
            _ => return Err(stale()),
        };
        Ok((*seq, allow))
    }

    fn verify(
        &self,
        s: &OrchestrationStore,
        origin: &Origin,
        id: &str,
        p: &PendingPermission,
        now: i64,
    ) -> Result<(Envelope, i64, bool)> {
        crate::orchestration::grant_lineage::dispatch_binding(
            s,
            &origin.claim.run_id,
            &origin.claim.dispatch_id,
            now,
        )?;
        let args = provider_permission_args(p);
        let binding = Envelope::parse(&self.raw)?;
        binding.validate(&p.tool_name, &args)?;
        let marker = binding.link()?;
        if binding.codex_resident.is_some() != (origin.provider()? == "codex")
            || binding.claude_resident.is_some() != (origin.provider()? == "claude-code")
            || origin
                .accepted_turn
                .as_ref()
                .is_some_and(|turn| Some(turn) != p.key.turn_ref.as_ref())
        {
            return Err(stale());
        }
        let preview: Value = serde_json::from_str(&self.preview).map_err(|_| stale())?;
        let plan = OperationPlan {
            run_id: origin.claim.run_id.clone(),
            task_id: origin.claim.task_id.clone(),
            dispatch_id: origin.claim.dispatch_id.clone(),
            target_id: p.tool_name.clone(),
            command: format!("provider.{}", p.tool_name),
            canonical_args: args,
            person_only: false,
            owner_label: self.owner.clone(),
            preview,
            expires_at_ms: Some(self.expiry),
        };
        if marker.generation != s.generation()
            || self.hash != compute_preview_hash(&plan)
            || marker.origin != origin.fingerprint(s, id, &self.hash, self.created, self.expiry)?
            || p.key.session_ref != origin.session
            || marker.at > now
            || now >= self.expiry
        {
            return Err(stale());
        }
        let (seq, allow) = self.event(s, origin, id, now)?;
        Ok((binding, seq, allow))
    }
}

#[derive(Debug)]
pub(super) struct Sending {
    raw: String,
    at: i64,
    seq: i64,
    pub allow: bool,
    owner: String,
    revision: i64,
    principal: String,
    decision: String,
}

pub(super) fn begin(
    s: &mut OrchestrationStore,
    origin: &Origin,
    id: &str,
    p: &PendingPermission,
    source: Source,
    now: i64,
) -> Result<Sending> {
    if s.conn.is_autocommit() {
        return Err(stale());
    }
    let row = Decision::get(s, origin, id, p)?;
    let (mut binding, seq, allow) = row.verify(s, origin, id, p, now)?;
    let command = binding.command.clone();
    let marker = binding.link_mut()?;
    let recovered = match source {
        Source::Live(value) if value == allow => false,
        Source::Ledger(expected)
            if expected == seq
                && row.principal == "desktop-human"
                && row.owner == "main"
                && row.revision == 1 =>
        {
            true
        }
        _ => return Err(stale()),
    };
    if row.consumed.is_some()
        || marker.phase != Phase::Waiting
        || marker.decision.is_some()
        || marker.recovered
    {
        return Err(stale());
    }
    if allow {
        s.consume_approval_bound(
            id,
            &command,
            &p.tool_name,
            &provider_permission_args(p),
            Some(&origin.claim.dispatch_id),
            false,
            now,
        )?;
    } else if s
        .conn
        .execute(
            "UPDATE approvals SET consumed_at=?2 WHERE id=?1 AND state='denied'
         AND consumed_at IS NULL AND expires_at>?2",
            params![id, now],
        )
        .map_err(|_| stale())?
        != 1
    {
        return Err(stale());
    }
    marker.decision = Some(seq);
    marker.phase = Phase::Writing;
    marker.recovered = recovered;
    marker.at = now;
    let raw = write(s, &origin.claim, id, &row.raw, &binding)?;
    let at = s
        .conn
        .query_row("SELECT consumed_at FROM approvals WHERE id=?1", [id], |r| {
            r.get(0)
        })
        .map_err(|_| stale())?;
    Ok(Sending {
        raw,
        at,
        seq,
        allow,
        owner: row.owner,
        revision: row.revision,
        principal: row.principal,
        decision: row.decision,
    })
}

impl Sending {
    pub(super) fn validate(
        &self,
        s: &OrchestrationStore,
        origin: &Origin,
        id: &str,
        p: &PendingPermission,
        now: i64,
    ) -> Result<()> {
        let row = Decision::get(s, origin, id, p)?;
        let (_, seq, allow) = row.verify(s, origin, id, p, now)?;
        if row.consumed != Some(self.at)
            || self.raw != row.raw
            || row.owner != self.owner
            || row.revision != self.revision
            || row.principal != self.principal
            || row.decision != self.decision
            || seq != self.seq
            || allow != self.allow
        {
            return Err(stale());
        }
        if allow {
            s.verify_consumed_approval_live(id, now)?;
        }
        Ok(())
    }

    pub(super) fn finish(
        &self,
        s: &mut OrchestrationStore,
        origin: &Origin,
        id: &str,
        ok: bool,
        now: i64,
    ) -> Result<()> {
        let mut binding = Envelope::parse(&self.raw)?;
        let marker = binding.link_mut()?;
        if marker.phase != Phase::Writing || marker.decision != Some(self.seq) {
            return Err(stale());
        }
        marker.phase = if ok { Phase::Written } else { Phase::Unknown };
        marker.at = now.max(marker.at);
        write(s, &origin.claim, id, &self.raw, &binding).map(drop)
    }
}

pub(super) fn block(
    s: &mut OrchestrationStore,
    claim: &ClaimedDispatch,
    id: &str,
    now: i64,
) -> Result<()> {
    let raw: Option<String> = s
        .conn
        .query_row(
            "SELECT action_binding_json FROM approvals WHERE id=?1 AND consumed_at IS NULL AND state IN ('allowed','denied','invalidated','expired')",
            [id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|_| stale())?;
    let Some(raw) = raw else { return Ok(()) };
    let mut binding = Envelope::parse(&raw)?;
    let marker = binding.link_mut()?;
    if marker.phase != Phase::Waiting || marker.generation != s.generation() {
        return Err(stale());
    }
    marker.phase = Phase::Blocked;
    marker.at = now.max(marker.at);
    write(s, claim, id, &raw, &binding).map(drop)
}
