//! Rebuild the accounts removed by adjacent approvals. A separate interval
//! review may cross an unchanged roster or an explicitly verified readmission.
use super::*;
use crate::orchestration::budget_cycles::restricted::{Readmission, ReplacementHistory, Returning};

#[path = "restricted_rejoined.rs"]
mod rejoined;
use rejoined::Reentries;

struct Departed {
    member: Member,
    paid_close: i64,
    prior_digest: String,
    prior_approved: i64,
    point: ReductionPoint,
}

struct Reduction {
    previous: i64,
    limit: String,
    at: i64,
    prior: String,
    current: String,
}

impl OriginalFunding {
    fn reduction(&self, s: &OrchestrationStore) -> Result<Reduction> {
        let mut query = s
            .conn
            .prepare(
                "SELECT a.previous_reset_at_ms,b.previous_limit_nano,a.renewed_at_ms,
                    a.restricted_funding_json,b.restricted_funding_json
             FROM budget_cycle_rollovers a
             JOIN budget_cycle_rollovers b ON b.scope_key=a.scope_key
              AND b.previous_reset_at_ms=a.next_reset_at_ms
             WHERE a.scope_key=?1 AND a.next_reset_at_ms=?2 AND b.next_reset_at_ms=?3
               AND b.renewed_at_ms=?4 AND a.previous_reset_at_ms<=a.renewed_at_ms
               AND a.renewed_at_ms<a.next_reset_at_ms
               AND a.renewed_by='desktop-human' AND b.renewed_by='desktop-human'
               AND NOT EXISTS(SELECT 1 FROM budget_cycle_rollovers x
                  WHERE x.scope_key=a.scope_key AND x.previous_reset_at_ms>a.previous_reset_at_ms
                   AND x.previous_reset_at_ms<b.previous_reset_at_ms)
             LIMIT 2",
            )
            .map_err(|_| reset_required())?;
        let mut rows = query
            .query(params![
                self.scope,
                self.previous,
                self.closing,
                self.approved
            ])
            .map_err(|_| reset_required())?;
        let row = rows
            .next()
            .map_err(|_| reset_required())?
            .ok_or_else(reset_required)?;
        let source = Reduction {
            previous: row.get(0).map_err(|_| reset_required())?,
            limit: row.get(1).map_err(|_| reset_required())?,
            at: row.get(2).map_err(|_| reset_required())?,
            prior: row.get(3).map_err(|_| reset_required())?,
            current: row.get(4).map_err(|_| reset_required())?,
        };
        let active: Funding =
            serde_json::from_str(&source.current).map_err(|_| reset_required())?;
        if active.members != self.members
            || rows.next().map_err(|_| reset_required())?.is_some()
            || self.group_digest != hash(&source.current)
        {
            return Err(reset_required());
        }
        Ok(source)
    }

    fn predecessor(
        &self,
        s: &OrchestrationStore,
        allow_retained: bool,
        allow_return: bool,
    ) -> Result<(Self, Vec<Member>, Vec<Member>)> {
        let change = self.reduction(s)?;
        let grant: Funding = serde_json::from_str(&change.prior).map_err(|_| reset_required())?;
        if (!allow_retained && grant.members.len() <= self.members.len())
            || grant.members.len() > 7
            || grant.amount != change.limit
            || grant.validate(
                s,
                &self.scope,
                change.previous,
                self.previous,
                change.limit.parse().map_err(|_| reset_required())?,
                change.at,
                None,
            )? != change.prior
        {
            return Err(reset_required());
        }
        grant.verify(s, change.at)?;
        let mut remaining = grant.members.clone();
        let mut added = Vec::new();
        // Verify continuity by proof, even if the display order changed.
        // The current turn and each earlier opening are verified separately
        // by the ordinary paying-member checks before and inside the close.
        for member in &self.members {
            let Some(index) = remaining.iter().position(|seen| seen.key == member.key) else {
                if !allow_return {
                    return Err(reset_required());
                }
                added.push(member.clone());
                continue;
            };
            let original = remaining.remove(index);
            // A grant may retain a never-used ceiling. The signed terms and
            // complete identity must match, including the absence of payment
            // records. A returning contributor still has to prove that its
            // personal ledger stayed unused through the current close.
            if allow_retained && member.opening.is_none() && *member == original {
                continue;
            }
            member.follows(&original, change.previous)?;
        }
        let prior = Self {
            scope: self.scope.clone(),
            previous: change.previous,
            closing: self.previous,
            approved: change.at,
            group_digest: hash(&change.prior),
            members: grant.members,
        };
        Ok((prior, remaining, added))
    }

    /// Prove that a different payer's later charge was made after this
    /// account left. A same-size grant is not an exit. All intermediate
    /// grants must retain the original identities and payment ancestry.
    pub(in crate::orchestration::budget_cycles::restricted) fn verified_departure(
        s: &OrchestrationStore,
        run_scope: &str,
        grant: &Funding,
        approved: i64,
        account: &str,
        key: &str,
    ) -> Result<bool> {
        let scope = hash(account);
        if grant
            .members
            .iter()
            .any(|m| m.key == key || m.scope == scope)
        {
            return Ok(false);
        }
        let mut current = Self {
            scope: run_scope.to_owned(),
            previous: grant.previous,
            closing: grant.next,
            approved,
            group_digest: hash(&json!(grant).to_string()),
            members: grant.members.clone(),
        };
        let mut returns = Reentries::new(&current, true);
        let mut found = false;
        for steps_back in 1..=MAX_REVIEW_PERIODS {
            let (prior, removed, added) = current.predecessor(s, true, true)?;
            for original in returns.observe_charge(added, removed, steps_back, prior.previous)? {
                if original.key == key || original.scope == scope {
                    if original.key != key || original.scope != scope || original.end < grant.next {
                        return Ok(false);
                    }
                    if found {
                        return Ok(false);
                    }
                    original.same(s, account)?;
                    found = true;
                }
            }
            if found && returns.complete() {
                return Ok(true);
            }
            current = prior;
        }
        Ok(false)
    }

    fn candidates(
        &self,
        s: &OrchestrationStore,
        mode: Readmission,
        now: i64,
    ) -> Result<(Vec<Departed>, Option<String>)> {
        let depth = mode
            .review_depth(self.members.len())
            .ok_or_else(reset_required)?;
        let absent = matches!(mode, Readmission::Absent(_));
        let remaining = matches!(
            mode,
            Readmission::Remaining(_)
                | Readmission::Replacement {
                    history: ReplacementHistory::JointExit(_),
                    ..
                }
        );
        let staggered = matches!(mode, Readmission::Staggered(_));
        let last_return = remaining || staggered;
        let rejoined = last_return
            || absent
            || matches!(mode, Readmission::Rejoined(_) | Readmission::Repeated(_));
        let single_gap = matches!(
            mode,
            Readmission::SingleGap(_)
                | Readmission::Replacement {
                    history: ReplacementHistory::SingleExit(_),
                    ..
                }
        );
        let interval = single_gap || rejoined || matches!(mode, Readmission::Window(_));
        let mut returns = Reentries::for_review(self, mode);
        let mut periods = Vec::new();
        let mut evidence = Vec::new();
        let mut result = Vec::new();
        let mut predecessor = None;
        let mut reductions = 0;
        for steps_back in 1..=depth {
            let current = predecessor.as_ref().unwrap_or(self);
            let (prior, removed, added) = current.predecessor(s, interval, rejoined)?;
            // The owner names the exact span back to this single departure.
            // Reject an earlier, wider prefix even if the same member left.
            if single_gap && removed.len() != usize::from(steps_back == depth) {
                return Err(reset_required());
            }
            // The oldest approval must be the common departure. Subsequent
            // approvals can only retain or restore members of that group.
            if remaining {
                let oldest = steps_back == depth;
                if (oldest && (removed.len() < 2 || !added.is_empty()))
                    || (!oldest && !removed.is_empty())
                {
                    return Err(reset_required());
                }
            }
            // Walking backwards we must see every return before any
            // departure. The earliest approval must itself be a reduction,
            // not an arbitrary unchanged prefix. Reentries still checks
            // every restored identity against its own earlier departure.
            if staggered {
                if (steps_back == depth && removed.is_empty())
                    || (reductions > 0 && !added.is_empty())
                {
                    return Err(reset_required());
                }
                reductions += usize::from(!removed.is_empty());
            }
            let removed = returns.observe(added, removed, steps_back, prior.previous)?;
            if interval {
                periods.push(MembershipStep {
                    closed_at_ms: current.previous,
                    approved_at_ms: current.approved,
                    before: prior.members.len(),
                    after: current.members.len(),
                    rejoined: None,
                    past_returns: None,
                });
                // Bind even an approval where nobody left. A subsequent
                // subset selection must carry the complete original chain.
                evidence.push(json!([
                    current.group_digest,
                    current.approved,
                    prior.group_digest,
                    prior.approved,
                    prior.previous
                ]));
            }
            for member in removed {
                result.push(Departed {
                    member,
                    paid_close: prior.previous,
                    prior_digest: prior.group_digest.clone(),
                    prior_approved: prior.approved,
                    point: ReductionPoint {
                        steps_back,
                        closed_at_ms: current.previous,
                        approved_at_ms: current.approved,
                        periods: None,
                    },
                });
            }
            predecessor = Some(prior);
        }
        let final_repeat = matches!(mode, Readmission::Repeated(_)) && result.len() == 1;
        if result.len() + self.members.len() > 7
            || result.is_empty()
            || (staggered && reductions < 2)
            || (last_return && result.len() != 1)
            || (final_repeat
                && (result[0].point.steps_back != depth || !returns.shares_initial_exit(depth)))
            || (mode.grouped()
                && !last_return
                && !absent
                && !single_gap
                && !final_repeat
                && result.len() < 2)
            || (!mode.grouped() && result.len() != 1)
        {
            return Err(reset_required());
        }
        let chain = if interval {
            if rejoined {
                let run = self.scope.strip_prefix("run:").ok_or_else(reset_required)?;
                returns.describe(s, run, now, &mut periods)?;
            } else if !periods.iter().any(|step| step.before == step.after) {
                return Err(reset_required());
            }
            for row in &mut result {
                if absent {
                    returns.restore_candidate(&mut row.member, row.paid_close)?;
                }
                row.point.periods = Some(periods.clone());
            }
            Some(hash(&json!(evidence).to_string()))
        } else {
            None
        };
        Ok((result, chain))
    }

    pub(in crate::orchestration) fn readmit(
        &self,
        s: &OrchestrationStore,
        now: i64,
        mode: Readmission,
    ) -> Result<Vec<Returning>> {
        if !(1..=6).contains(&self.members.len()) || self.closing > now {
            return Err(reset_required());
        }
        let run = self.scope.strip_prefix("run:").ok_or_else(reset_required)?;
        let (departed, chain) = self.candidates(s, mode, now)?;
        let count = departed.len();
        let mut keys = departed
            .iter()
            .map(|row| row.member.key.as_str())
            .collect::<BTreeSet<_>>();
        let full_roster = matches!(
            mode,
            Readmission::Replacement { .. } | Readmission::Remaining(_) | Readmission::Staggered(_)
        ) || (count == 1 && matches!(mode, Readmission::Repeated(_)));
        if full_roster {
            keys.extend(self.members.iter().map(|member| member.key.as_str()));
        }
        if keys.len() != count + if full_roster { self.members.len() } else { 0 } {
            return Err(reset_required());
        }
        let mut proofs = dispatch_witnesses(s, run, &keys, now, full_roster)?;
        // Recheck the original dispatch pins for everyone, including a
        // payer who returned partway through the interval or is leaving.
        let chain = if full_roster {
            let mut payers = Vec::with_capacity(self.members.len());
            let mut exits = 0;
            for member in &self.members {
                let (identity, evidence) = proofs.remove(&member.key).ok_or_else(reset_required)?;
                if let Readmission::Replacement { leaving, .. } = mode {
                    exits += usize::from(
                        identity.account_alias(s.generation()).as_bytes() == leaving.as_slice(),
                    );
                }
                let scope = build_budget_scope_key(
                    &identity.account,
                    &identity.provider,
                    "local",
                    run,
                    Some(member.end),
                );
                member.same(s, &scope)?;
                payers.push((&member.key, evidence));
            }
            let evidence = match mode {
                Readmission::Replacement {
                    leaving, history, ..
                } if exits == 1 => {
                    // Keep the exact previous evidence for the two existing
                    // choices. A joint exit must never reuse their approvals.
                    let (domain, gap) = match history {
                        ReplacementHistory::LastClose => {
                            ("taomni.restricted.replacement-pins.v2", None)
                        }
                        ReplacementHistory::SingleExit(n) => {
                            ("taomni.restricted.replacement-pins.v2", Some(n))
                        }
                        ReplacementHistory::JointExit(n) => {
                            ("taomni.restricted.replace-remaining-pins.v1", Some(n))
                        }
                    };
                    if gap.is_some() != chain.is_some() {
                        return Err(reset_required());
                    }
                    json!([
                        domain,
                        self.group_digest,
                        self.approved,
                        leaving,
                        gap,
                        chain,
                        payers
                    ])
                }
                Readmission::Remaining(depth)
                | Readmission::Staggered(depth)
                | Readmission::Repeated(depth)
                    if chain.is_some() =>
                {
                    json!([
                        match mode {
                            Readmission::Repeated(_) => "taomni.restricted.last-repeated-pins.v1",
                            Readmission::Staggered(_) => "taomni.restricted.staggered-pins.v1",
                            _ => "taomni.restricted.remaining-pins.v1",
                        },
                        self.group_digest,
                        self.approved,
                        depth,
                        chain,
                        payers
                    ])
                }
                _ => return Err(reset_required()),
            };
            Some(hash(&evidence.to_string()))
        } else {
            chain
        };
        let mut restored = Vec::with_capacity(count);
        for row in departed {
            let mut candidate = row.member;
            if candidate.end <= now {
                return Err(reset_required());
            }
            let kind = if candidate.opening.is_some() {
                Retirement::Inactive
            } else {
                Retirement::Unused
            };
            let domain = match mode {
                Readmission::Single(expected) | Readmission::Replacement { kind: expected, .. }
                    if kind != expected =>
                {
                    return Err(reset_required());
                }
                Readmission::Replacement {
                    kind: Retirement::Unused,
                    ..
                } => "taomni.restricted.replace-unused.v2",
                Readmission::Replacement {
                    kind: Retirement::Inactive,
                    ..
                } => "taomni.restricted.replace-inactive.v2",
                Readmission::Single(Retirement::Unused) => "taomni.restricted.readmit.v1",
                Readmission::Single(Retirement::Inactive) => {
                    "taomni.restricted.readmit-inactive.v1"
                }
                Readmission::Group => "taomni.restricted.readmit-group.v1",
                Readmission::Series(_) => "taomni.restricted.readmit-series.v1",
                Readmission::Window(_) => "taomni.restricted.readmit-window.v1",
                Readmission::SingleGap(_) => "taomni.restricted.readmit-single-gap.v1",
                Readmission::Remaining(_) => "taomni.restricted.readmit-remaining.v1",
                Readmission::Staggered(_) => "taomni.restricted.readmit-staggered.v1",
                Readmission::Rejoined(_) => "taomni.restricted.readmit-rejoined.v1",
                Readmission::Repeated(_) if count == 1 => {
                    "taomni.restricted.readmit-last-repeated.v1"
                }
                Readmission::Repeated(_) => "taomni.restricted.readmit-repeated.v1",
                Readmission::Absent(_) => "taomni.restricted.readmit-absent.v1",
                _ => return Err(reset_required()),
            };
            if kind == Retirement::Inactive && !matches!(mode, Readmission::Absent(_)) {
                candidate.restore_inactive(row.paid_close)?;
            }
            let (identity, evidence) = proofs.remove(&candidate.key).ok_or_else(reset_required)?;
            let mut record = candidate.unused(s, self, &identity, &evidence, kind, now)?;
            let scope = build_budget_scope_key(
                &identity.account,
                &identity.provider,
                "local",
                run,
                Some(candidate.end),
            );
            record.source_review = match mode {
                Readmission::Window(depth)
                | Readmission::SingleGap(depth)
                | Readmission::Remaining(depth)
                | Readmission::Staggered(depth)
                | Readmission::Replacement {
                    history:
                        ReplacementHistory::SingleExit(depth) | ReplacementHistory::JointExit(depth),
                    ..
                }
                | Readmission::Rejoined(depth)
                | Readmission::Repeated(depth)
                | Readmission::Absent(depth) => {
                    record.reduction = Some(row.point);
                    hash(
                        &json!([
                            domain,
                            self.group_digest,
                            depth,
                            chain.as_deref().ok_or_else(reset_required)?,
                            row.prior_digest,
                            row.prior_approved,
                            record.reduction,
                            record.source_review
                        ])
                        .to_string(),
                    )
                }
                Readmission::Series(depth) => {
                    record.reduction = Some(row.point);
                    hash(
                        &json!([
                            domain,
                            self.group_digest,
                            depth,
                            row.prior_digest,
                            row.prior_approved,
                            record.reduction,
                            record.source_review
                        ])
                        .to_string(),
                    )
                }
                Readmission::Replacement {
                    history: ReplacementHistory::LastClose,
                    ..
                } => hash(
                    &json!([
                        domain,
                        self.group_digest,
                        chain.as_deref().ok_or_else(reset_required)?,
                        row.prior_digest,
                        row.prior_approved,
                        self.approved,
                        record.source_review
                    ])
                    .to_string(),
                ),
                _ => hash(
                    &json!([
                        domain,
                        self.group_digest,
                        row.prior_digest,
                        row.prior_approved,
                        self.approved,
                        record.source_review
                    ])
                    .to_string(),
                ),
            };
            restored.push((record, candidate, scope));
        }
        restored.sort_by(|left, right| left.0.account_alias.cmp(&right.0.account_alias));
        if restored.len() != count
            || !proofs.is_empty()
            || restored
                .windows(2)
                .any(|pair| pair[0].0.account_alias == pair[1].0.account_alias)
        {
            return Err(reset_required());
        }
        Ok(restored)
    }
}
