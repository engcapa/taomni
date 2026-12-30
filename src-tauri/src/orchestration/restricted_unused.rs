//! Removing a completely unused original ceiling does not require a new
//! provider report for that login. It can never make the login eligible.
//! Verify the original private approval and the absence of every debit,
//! reservation, pending actor and competing account policy separately.
use super::*;
use crate::orchestration::{billing_identity, budget_store::build_budget_scope_key};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration) struct Unused {
    pub(in crate::orchestration) account_alias: String,
    provider: String,
    issuer_alias: String,
    limit_nano: String,
    pub(in crate::orchestration) reset_at_ms: i64,
    source_review: String,
}

// The original proof key is a full login identity, not an account label.
// Only an attested dispatch of this exact run can identify the unused
// participant. Never choose a session by position, display name or amount.
fn witnesses(
    s: &OrchestrationStore,
    run: &str,
    absent: &BTreeSet<&str>,
    now: i64,
) -> Result<BTreeMap<String, (Identity, Vec<String>)>> {
    let mut q=s.conn.prepare(
        "SELECT d.id,b.identity_json,d.state,p.verified_at_ms,b.verified_at_ms
         FROM tasks t JOIN dispatches d ON d.task_id=t.id
         JOIN billing_identities b ON b.dispatch_id=d.id
         JOIN dispatch_billing_pins p ON p.dispatch_id=d.id AND p.epoch=d.epoch
         WHERE t.run_id=?1 AND t.parent_task_id IS NULL AND d.environment_id='local'
           AND p.profile_generation=?2 AND b.profile_generation=?2 AND d.slot_held=0
           AND d.state IN ('settled','fenced') AND b.identity_json=p.identity_json
           AND length(CAST(b.identity_json AS BLOB)) BETWEEN 1 AND 4096
           AND p.verified_at_ms BETWEEN 1 AND ?3 AND b.verified_at_ms BETWEEN p.verified_at_ms AND ?3
           AND EXISTS (SELECT 1 FROM sessions x WHERE x.dispatch_id=d.id
               AND x.native_session_ref=b.native_session_ref AND x.provider=json_extract(b.identity_json,'$.provider'))
         ORDER BY d.id LIMIT 1025"
    ).map_err(|_|reset_required())?;
    let rows = q
        .query_map(params![run, s.generation(), now], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
            ))
        })
        .map_err(|_| reset_required())?;
    let mut evidence = BTreeMap::new();
    for (index, row) in rows.enumerate() {
        if index >= 1024 {
            return Err(reset_required());
        }
        let (id, raw, state, at, verified) = row.map_err(|_| reset_required())?;
        let identity: Identity = serde_json::from_str(&raw).map_err(|_| reset_required())?;
        let key = billing_admission::proof_key(&identity)?;
        if !absent.contains(key.as_str()) {
            continue;
        }
        if !identity.trusted()
            || (state == "fenced" && !s.has_fenced_exit_proof(&id)?)
            || serde_json::to_string(&identity).map_err(|_| reset_required())? != raw
        {
            return Err(reset_required());
        }
        s.check_login_generation(&identity)?;
        let binding = billing_identity::reservation_witness(s, &id, &identity, now, &key)?
            .ok_or_else(reset_required)?;
        let fingerprint = hash(&json!([id, at, verified, state, binding]).to_string());
        let candidate = evidence
            .entry(key)
            .or_insert_with(|| (identity.clone(), Vec::new()));
        if candidate.0 != identity {
            return Err(reset_required());
        }
        candidate.1.push(fingerprint);
    }
    if evidence.len() != absent.len() {
        return Err(reset_required());
    }
    Ok(evidence)
}

impl Member {
    fn unused(
        &self,
        s: &OrchestrationStore,
        run: &str,
        identity: &Identity,
        proof: &[String],
        now: i64,
    ) -> Result<Unused> {
        if self.opening.is_some()
            || self.end <= now
            || proof.is_empty()
            || billing_admission::proof_key(identity)? != self.key
        {
            return Err(reset_required());
        }
        let scope = build_budget_scope_key(
            &identity.account,
            &identity.provider,
            "local",
            run,
            Some(self.end),
        );
        self.same(s, &scope)?;
        let agent = match identity.provider.as_str() {
            "claude-code" => "Claude Code",
            "codex" => "Codex",
            "google-gemini" => "ACP · Gemini",
            _ => return Err(reset_required()),
        };
        let applicable: Vec<_> = s
            .matching_budget_scopes(Some(run), agent, "local", None)?
            .into_iter()
            .filter(|k| {
                super::super::budget_scope::requires_account_attestation(k)
                    && billing_admission::applies(k, &identity.account)
            })
            .collect();
        if applicable != [scope.clone()] || s.budget_scope_has_unresolved_actor(&scope)? {
            return Err(reset_required());
        }
        let isolated: bool = s
            .conn
            .query_row(
                "SELECT (SELECT COUNT(*) FROM budget_reservations WHERE scope_key=?1)=1
                AND NOT EXISTS(SELECT 1 FROM budget_cycle_rollovers WHERE scope_key=?1)
                AND NOT EXISTS(SELECT 1 FROM budget_blocks WHERE scope_key=?1)
                AND EXISTS(SELECT 1 FROM budget_reservations b
                    JOIN settings a ON a.key=?2 AND a.updated_at=b.updated_at_ms
                    WHERE b.scope_key=?1 AND b.dispatch_id='__policy__' AND b.turn_id='__policy__'
                     AND b.state='policy' AND b.warned_80=0 AND b.reserved_nano='0'
                     AND b.settled_nano='0' AND a.updated_at BETWEEN 1 AND ?3)",
                params![
                    scope,
                    super::super::budget_scope::personal_limit(&scope),
                    now
                ],
                |r| r.get(0),
            )
            .map_err(|_| reset_required())?;
        let status = s.query_budget_status(&scope)?;
        if !isolated
            || status.blocked
            || status.previous_period_unresolved
            || status.total_committed_nano != "0"
            || status.reserved_nano != "0"
            || status.unknown_nano != "0"
            || status.historical_settled_nano != "0"
            || status.late_settled_carry_nano != "0"
            || status.settled_nano != "0"
        {
            return Err(reset_required());
        }
        let issuer = hash(
            &json!([
                "taomni.subscription.issuer-alias.v1",
                s.generation(),
                identity.provider,
                identity.issuer
            ])
            .to_string(),
        );
        Ok(Unused {
            account_alias: identity.account_alias(s.generation()),
            provider: identity.provider.clone(),
            issuer_alias: issuer[..16].to_owned(),
            limit_nano: self.limit.clone(),
            reset_at_ms: self.end,
            source_review: hash(
                &json!([
                    "taomni.restricted.unused.v1",
                    s.generation(),
                    run,
                    self,
                    proof
                ])
                .to_string(),
            ),
        })
    }
}

impl OriginalFunding {
    pub(in crate::orchestration) fn retiring(
        &self,
        s: &OrchestrationStore,
        accounts: &[String],
        members: &[Member],
        now: i64,
    ) -> Result<Vec<Unused>> {
        let run = self.scope.strip_prefix("run:").ok_or_else(reset_required)?;
        let paid: BTreeSet<_> = members.iter().map(|m| m.key.as_str()).collect();
        if paid.is_empty()
            || paid.len() != members.len()
            || paid.len() >= self.members.len()
            || members.iter().any(|m| m.paid_summary().is_none())
        {
            return Err(reset_required());
        }
        // Verify the full set of paying identities, preserving all earlier
        // paired payments, before accounting for each absent participant.
        let covered = Self {
            scope: self.scope.clone(),
            previous: self.previous,
            closing: self.closing,
            members: self
                .members
                .iter()
                .filter(|m| paid.contains(m.key.as_str()))
                .cloned()
                .collect(),
        };
        covered.verify_members(s, accounts, members)?;
        let missing: Vec<_> = self
            .members
            .iter()
            .filter(|m| !paid.contains(m.key.as_str()))
            .collect();
        let keys = missing.iter().map(|m| m.key.as_str()).collect();
        let identities = witnesses(s, run, &keys, now)?;
        let mut result = Vec::new();
        for member in missing {
            let (identity, proof) = identities.get(&member.key).ok_or_else(reset_required)?;
            result.push(member.unused(s, run, identity, proof, now)?);
        }
        result.sort_by(|a, b| a.account_alias.cmp(&b.account_alias));
        if result.len() + members.len() != self.members.len()
            || result
                .windows(2)
                .any(|rows| rows[0].account_alias == rows[1].account_alias)
        {
            return Err(reset_required());
        }
        Ok(result)
    }
}
