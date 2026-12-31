//! Readmit one unspent or previously debited personal limit after an intervening
//! period. Only the immediate, audited reduction can identify the candidate.
use super::*;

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

    pub(in crate::orchestration) fn readmit(
        &self,
        s: &OrchestrationStore,
        now: i64,
        kind: Retirement,
    ) -> Result<(Unused, Member, String)> {
        if !(1..=6).contains(&self.members.len()) || self.closing > now {
            return Err(reset_required());
        }
        let run = self.scope.strip_prefix("run:").ok_or_else(reset_required)?;
        let change = self.reduction(s)?;
        let grant: Funding = serde_json::from_str(&change.prior).map_err(|_| reset_required())?;
        if grant.members.len() != self.members.len() + 1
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
        let mut remaining = grant.members;
        // Verify continuity by proof, even if the display order changed.
        // The current turn and each earlier opening are verified separately
        // by the ordinary paying-member checks before and inside the close.
        for member in &self.members {
            let index = remaining
                .iter()
                .position(|seen| seen.key == member.key)
                .ok_or_else(reset_required)?;
            member.follows(&remaining.remove(index), change.previous)?;
        }
        let mut candidate = remaining.pop().ok_or_else(reset_required)?;
        if candidate.end <= now {
            return Err(reset_required());
        }
        let domain = match kind {
            Retirement::Unused if candidate.opening.is_none() => "taomni.restricted.readmit.v1",
            Retirement::Inactive => {
                candidate.restore_inactive(change.previous)?;
                "taomni.restricted.readmit-inactive.v1"
            }
            _ => return Err(reset_required()),
        };
        let keys = BTreeSet::from([candidate.key.as_str()]);
        let (identity, evidence) = witnesses(s, run, &keys, now)?
            .remove(&candidate.key)
            .ok_or_else(reset_required)?;
        let mut record = candidate.unused(s, self, &identity, &evidence, kind, now)?;
        let scope = build_budget_scope_key(
            &identity.account,
            &identity.provider,
            "local",
            run,
            Some(candidate.end),
        );
        record.source_review = hash(
            &json!([
                domain,
                self.group_digest,
                hash(&change.prior),
                change.at,
                self.approved,
                record.source_review,
            ])
            .to_string(),
        );
        Ok((record, candidate, scope))
    }
}
