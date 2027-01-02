//! Read-only historical charge attribution, never a new readmission.
use super::*;

impl OriginalFunding {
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
        let mut unchanged = true;
        for steps_back in 1..=MAX_REVIEW_PERIODS {
            let (prior, removed, added) = current.predecessor(s, true, true)?;
            if !added.is_empty() && !removed.is_empty() {
                // Only the reviewed payer's own explicitly attested replacement
                // is terminal proof; never walk across an unrelated swap.
                let ([outgoing], [incoming]) = (removed.as_slice(), added.as_slice()) else {
                    return Ok(false);
                };
                if !unchanged
                    || found
                    || outgoing.key != key
                    || outgoing.scope != scope
                    || outgoing.end < grant.next
                {
                    return Ok(false);
                }
                outgoing.same(s, account)?;
                return current.joint_departure(s, &prior, outgoing, incoming);
            }
            unchanged &= added.is_empty() && removed.is_empty();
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
}

impl OriginalFunding {
    fn joint_departure(
        &self,
        s: &OrchestrationStore,
        prior: &Self,
        outgoing: &Member,
        incoming: &Member,
    ) -> Result<bool> {
        let raw = self.reduction(s)?.current;
        let grant: Funding = serde_json::from_str(&raw).map_err(|_| reset_required())?;
        let Some(anchor) = grant.verify_master(s, self.approved)? else {
            return Ok(false);
        };
        let proof = grant.joint_receipt(s, self.approved, &anchor)?;
        if proof.prior != prior.group_digest
            || proof.prior_at != prior.approved
            || grant.previous != self.previous
            || grant.next != self.closing
            || json!(&grant).to_string() != raw
        {
            return Ok(false);
        }
        let seats = &proof.seats;
        let run = self.scope.strip_prefix("run:").ok_or_else(reset_required)?;
        let keys = seats
            .iter()
            .map(|r| r.member.key.as_str())
            .collect::<BTreeSet<_>>();
        let mut witnesses = dispatch_witnesses(s, run, &keys, self.approved, true)?;
        let mut payers = Vec::with_capacity(prior.members.len());
        let exit = seats
            .iter()
            .find(|r| r.role().ok() == Some("leave"))
            .ok_or_else(reset_required)?;
        let returning = seats.last().ok_or_else(reset_required)?;
        let leaving: [u8; 16] = exit
            .alias()?
            .as_bytes()
            .try_into()
            .map_err(|_| reset_required())?;
        if exit.member.key != outgoing.key || &returning.member != incoming {
            return Ok(false);
        }
        // The old roster order, not a display sort or the new roster order,
        // is what the original review used to bind its dispatch evidence.
        for former in &prior.members {
            let (identity, evidence) = witnesses.remove(&former.key).ok_or_else(reset_required)?;
            let row = seats
                .iter()
                .find(|r| r.member.key == former.key)
                .ok_or_else(reset_required)?;
            if identity.account_alias(s.generation()) != row.alias()? {
                return Ok(false);
            }
            let personal = build_budget_scope_key(
                &identity.account,
                &identity.provider,
                "local",
                run,
                Some(former.end),
            );
            row.member.follows(former, prior.previous)?;
            row.member.same(s, &personal)?;
            row.member
                .check_charge_history(s, &personal, &self.scope, self.previous)?;
            payers.push((&former.key, evidence));
        }
        let (identity, evidence) = witnesses.remove(&incoming.key).ok_or_else(reset_required)?;
        if identity.account_alias(s.generation()) != returning.alias()? || !witnesses.is_empty() {
            return Ok(false);
        }
        let personal = build_budget_scope_key(
            &identity.account,
            &identity.provider,
            "local",
            run,
            Some(incoming.end),
        );
        incoming.same(s, &personal)?;
        incoming.check_charge_history(s, &personal, &self.scope, self.previous)?;
        let (kind, consent_domain, record_domain) = match returning.role()? {
            "readmit" if incoming.opening.is_none() => (
                Retirement::Unused,
                "taomni.restricted.replace-unused.v2",
                "taomni.restricted.unused.v1",
            ),
            "readmitInactive" if incoming.opening.is_some() => (
                Retirement::Inactive,
                "taomni.restricted.replace-inactive.v2",
                "taomni.restricted.inactive.v1",
            ),
            _ => return Ok(false),
        };
        let mode = Readmission::Replacement {
            kind,
            leaving,
            history: ReplacementHistory::JointExit(proof.depth),
        };
        let (mut rows, chain) = prior.candidates(s, mode, self.approved)?;
        if rows.len() != 1 || chain.is_none() {
            return Ok(false);
        }
        let mut original = rows.pop().ok_or_else(reset_required)?;
        if kind == Retirement::Inactive {
            original.member.restore_inactive(original.paid_close)?
        }
        if &original.member != incoming {
            return Ok(false);
        }
        let recorded: Unused = serde_json::from_value(returning.consent["original"].clone())
            .map_err(|_| reset_required())?;
        let issuer = hash(
            &json!([
                "taomni.subscription.issuer-alias.v1",
                s.generation(),
                identity.provider,
                identity.issuer
            ])
            .to_string(),
        );
        let earlier = if kind == Retirement::Inactive {
            let (settled_nano, turns, periods) = incoming.opening_history()?;
            Some(EarlierUse {
                settled_nano,
                remaining_nano: incoming.capacity()?.to_string(),
                turns,
                periods,
            })
        } else {
            None
        };
        if recorded.provider != identity.provider
            || recorded.issuer_alias != issuer[..16]
            || recorded.lapsed.is_some()
            || recorded.earlier != earlier
        {
            return Ok(false);
        }
        let bound = hash(
            &json!([
                "taomni.restricted.replace-remaining-pins.v1",
                prior.group_digest,
                prior.approved,
                leaving,
                Some(proof.depth),
                chain,
                payers
            ])
            .to_string(),
        );
        let starting =
            hash(&json!([record_domain, s.generation(), run, incoming, evidence]).to_string());
        let source = hash(
            &json!([
                consent_domain,
                prior.group_digest,
                proof.depth,
                bound,
                original.prior_digest,
                original.prior_approved,
                original.point,
                starting
            ])
            .to_string(),
        );
        Ok(recorded.source_review == source
            && recorded.reduction.as_ref() == Some(&original.point)
            && recorded.limit_nano == incoming.limit
            && recorded.reset_at_ms == incoming.end)
    }
}
