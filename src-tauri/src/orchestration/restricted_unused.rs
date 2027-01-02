//! A member with no closing turn cannot receive a new grant. Reconcile
//! its original approval, login and private ledger independently. The
//! never-used route refuses any past payment. The separate history route
//! verifies every earlier pair against the immutable opening record.
use super::*;
use crate::orchestration::budget_cycles::restricted::MAX_REVIEW_PERIODS;
use crate::orchestration::{
    billing_identity, budget_actor_recovery::FENCED_EXIT, budget_store::build_budget_scope_key,
};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

#[path = "restricted_return.rs"]
mod returning;

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::orchestration) enum Retirement {
    Unused,
    Inactive,
    Lapsed,
}

fn explicit<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> std::result::Result<Option<bool>, D::Error> {
    bool::deserialize(input).map(Some)
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration) struct Unused {
    pub(in crate::orchestration) account_alias: String,
    provider: String,
    issuer_alias: String,
    limit_nano: String,
    pub(in crate::orchestration) reset_at_ms: i64,
    source_review: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "explicit"
    )]
    pub(in crate::orchestration) lapsed: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_history"
    )]
    earlier: Option<EarlierUse>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_reduction"
    )]
    reduction: Option<ReductionPoint>,
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReductionPoint {
    steps_back: usize,
    closed_at_ms: i64,
    approved_at_ms: i64,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_periods"
    )]
    periods: Option<Vec<MembershipStep>>,
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MembershipStep {
    closed_at_ms: i64,
    approved_at_ms: i64,
    before: usize,
    after: usize,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_reentries"
    )]
    rejoined: Option<Vec<Reentry>>,
    // Separate projection. A current-only client must never treat a
    // formerly readmitted candidate as a current contributor.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_past_returns"
    )]
    past_returns: Option<Vec<PastReturn>>,
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Reentry {
    account_alias: String,
    left_steps_back: usize,
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PastReturn {
    account_alias: String,
    left_steps_back: usize,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_latest_exit"
    )]
    latest_exit: Option<usize>,
}

#[path = "restricted_membership.rs"]
mod membership;
use membership::{present_latest_exit, present_past_returns, present_periods, present_reentries};

fn present_reduction<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<ReductionPoint>, D::Error> {
    let point = ReductionPoint::deserialize(d)?;
    if point.steps_back == 0
        || point.closed_at_ms <= 0
        || point.approved_at_ms < point.closed_at_ms
        || match &point.periods {
            Some(steps) => steps.get(point.steps_back - 1).is_none_or(|step| {
                step.before <= step.after
                    || step.closed_at_ms != point.closed_at_ms
                    || step.approved_at_ms != point.approved_at_ms
            }),
            None => point.steps_back > 6,
        }
    {
        return Err(serde::de::Error::custom(
            "unverified departure in renewal history",
        ));
    }
    Ok(Some(point))
}

#[derive(Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct EarlierUse {
    settled_nano: String,
    remaining_nano: String,
    turns: usize,
    periods: usize,
}

fn present_history<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<EarlierUse>, D::Error> {
    EarlierUse::deserialize(d).map(Some)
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
    dispatch_witnesses(s, run, absent, now, false)
}

// Full-roster reviews and reconstruction of an already approved joint
// replacement use the original approval time, not today's later receipt.
// A pin may predate dispatch creation; the actual session binding cannot.
// Keep the existing source fingerprint unchanged for proven older grants.
fn terminal_witness_before(
    s: &OrchestrationStore,
    dispatch: &str,
    bound_at: i64,
    reviewed_at: i64,
) -> Result<bool> {
    s.conn
        .query_row(
            &format!(
                "SELECT EXISTS(SELECT 1 FROM dispatches d
                 LEFT JOIN fenced_dispatch_exits f ON {FENCED_EXIT}
                 WHERE d.id=?1 AND d.slot_held=0
                 AND typeof(d.created_at)='integer' AND d.created_at<=?2
                 AND ((d.state='fenced' AND f.confirmed_at_ms BETWEEN ?2 AND ?3)
                   OR (d.state='settled' AND typeof(d.settled_at)='integer'
                       AND d.settled_at BETWEEN ?2 AND ?3)))"
            ),
            params![dispatch, bound_at, reviewed_at],
            |row| row.get(0),
        )
        .map_err(|_| reset_required())
}

fn dispatch_witnesses(
    s: &OrchestrationStore,
    run: &str,
    requested: &BTreeSet<&str>,
    now: i64,
    bind_session: bool,
) -> Result<BTreeMap<String, (Identity, Vec<String>)>> {
    let mut q=s.conn.prepare(
        "SELECT d.id,b.identity_json,d.state,p.verified_at_ms,b.verified_at_ms,d.epoch,b.native_session_ref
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
                if bind_session {
                    Some((row.get::<_, i64>(5)?, hash(&row.get::<_, String>(6)?)))
                } else {
                    None
                },
            ))
        })
        .map_err(|_| reset_required())?;
    let mut evidence = BTreeMap::new();
    for (index, row) in rows.enumerate() {
        if index >= 1024 {
            return Err(reset_required());
        }
        let (id, raw, state, at, verified, session) = row.map_err(|_| reset_required())?;
        let identity: Identity = serde_json::from_str(&raw).map_err(|_| reset_required())?;
        let key = billing_admission::proof_key(&identity)?;
        if !requested.contains(key.as_str()) {
            continue;
        }
        if !identity.trusted()
            || (state == "fenced" && !s.has_fenced_exit_proof(&id)?)
            || (bind_session && !terminal_witness_before(s, &id, verified, now)?)
            || serde_json::to_string(&identity).map_err(|_| reset_required())? != raw
        {
            return Err(reset_required());
        }
        s.check_login_generation(&identity)?;
        let binding = billing_identity::reservation_witness(s, &id, &identity, now, &key)?
            .ok_or_else(reset_required)?;
        // Matching the two session rows alone does not detect both being
        // changed together. Keep their private reference inside the digest.
        let fingerprint = match session {
            Some(pin) => hash(&json!([id, at, verified, state, binding, pin]).to_string()),
            None => hash(&json!([id, at, verified, state, binding]).to_string()),
        };
        let candidate = evidence
            .entry(key)
            .or_insert_with(|| (identity.clone(), Vec::new()));
        if candidate.0 != identity {
            return Err(reset_required());
        }
        candidate.1.push(fingerprint);
    }
    if evidence.len() != requested.len() {
        return Err(reset_required());
    }
    Ok(evidence)
}

impl Member {
    fn unused(
        &self,
        s: &OrchestrationStore,
        prior: &OriginalFunding,
        identity: &Identity,
        proof: &[String],
        kind: Retirement,
        now: i64,
    ) -> Result<Unused> {
        let run = prior
            .scope
            .strip_prefix("run:")
            .ok_or_else(reset_required)?;
        let elapsed = self.end <= now;
        if (self.opening.is_some() && kind == Retirement::Unused)
            || (elapsed && kind != Retirement::Lapsed)
            || self.end < prior.closing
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
            "deepseek" => "DeepSeek API",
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
        if applicable != [scope.clone()]
            || s.restricted_actor_unresolved(&scope, &prior.scope, &self.key)?
        {
            return Err(reset_required());
        }
        let earlier = if self.opening.is_some() {
            // The prior approval was issued for the period now ending.
            // Its opening refers to the previous close. Check that earlier
            // period and its complete ancestry, including account row count.
            self.recheck_opening(s, &scope, &prior.scope, prior.previous, true)?;
            let (settled_nano, turns, periods) = self.opening_history()?;
            Some(EarlierUse {
                settled_nano,
                remaining_nano: self.capacity()?.to_string(),
                turns,
                periods,
            })
        } else {
            self.never_used(s, &scope, now)?;
            None
        };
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
            lapsed: (kind == Retirement::Lapsed).then_some(elapsed),
            earlier,
            reduction: None,
            source_review: hash(
                &json!([
                    match kind {
                        Retirement::Unused => "taomni.restricted.unused.v1",
                        Retirement::Inactive => "taomni.restricted.inactive.v1",
                        Retirement::Lapsed => "taomni.restricted.lapsed.v1",
                    },
                    s.generation(),
                    run,
                    self,
                    proof
                ])
                .to_string(),
            ),
        })
    }

    fn never_used(&self, s: &OrchestrationStore, scope: &str, now: i64) -> Result<()> {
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
        Ok(())
    }
}

impl OriginalFunding {
    /// Classify only identities missing from the signed closing payments.
    /// Classification alone grants nothing. The caller must authenticate
    /// every absent participant via retiring() before disclosing any row.
    pub(in crate::orchestration) fn absent_class(
        &self,
        members: &[Member],
        now: i64,
    ) -> Result<Retirement> {
        let paid: BTreeSet<_> = members.iter().map(|m| &m.key).collect();
        let missing: Vec<_> = self
            .members
            .iter()
            .filter(|m| !paid.contains(&m.key))
            .collect();
        if missing.is_empty()
            || members.len() < 2
            || paid.len() != members.len()
            || missing.len() + paid.len() != self.members.len()
            || members.iter().all(|m| m.end <= now)
            || members.iter().all(|m| m.end > now)
            || members.iter().any(|m| m.paid_summary().is_none())
        {
            return Err(reset_required());
        }
        Ok(if missing.iter().any(|m| m.end <= now) {
            Retirement::Lapsed
        } else if missing.iter().any(|m| m.opening.is_some()) {
            Retirement::Inactive
        } else {
            Retirement::Unused
        })
    }

    pub(in crate::orchestration) fn retiring(
        &self,
        s: &OrchestrationStore,
        accounts: &[String],
        members: &[Member],
        kind: Retirement,
        now: i64,
        expired_payers: bool,
    ) -> Result<Vec<Unused>> {
        if expired_payers && self.absent_class(members, now)? != kind {
            return Err(reset_required());
        }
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
            approved: self.approved,
            group_digest: self.group_digest.clone(),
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
        let mut turns = 0usize;
        for m in members.iter().chain(missing.iter().copied()) {
            turns = turns
                .checked_add(m.billed_turns()?)
                .filter(|n| *n <= 1024)
                .ok_or_else(reset_required)?;
        }
        for member in missing {
            let (identity, proof) = identities.get(&member.key).ok_or_else(reset_required)?;
            result.push(member.unused(s, self, identity, proof, kind, now)?);
        }
        result.sort_by(|a, b| a.account_alias.cmp(&b.account_alias));
        let history = result.iter().any(|row| row.earlier.is_some());
        let elapsed = result.iter().any(|row| row.lapsed == Some(true));
        if (kind == Retirement::Lapsed) != elapsed
            || (!elapsed && (kind == Retirement::Inactive) != history)
            || (!expired_payers && members.iter().any(|m| m.end <= now))
            || result.len() + members.len() != self.members.len()
            || result
                .windows(2)
                .any(|rows| rows[0].account_alias == rows[1].account_alias)
        {
            return Err(reset_required());
        }
        Ok(result)
    }
}
