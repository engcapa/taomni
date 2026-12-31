//! A later approval may restore part of a previously reduced roster. Walk
//! backwards from today's payers, requiring the very same funding record on
//! either side of every absence. A new login cannot fill a vacancy.
use super::*;

struct Gap {
    restored: Member,
    joined: usize,
    left: Option<usize>,
}

pub(super) struct Reentries {
    active: BTreeSet<String>,
    gaps: BTreeMap<String, Gap>,
}

impl Reentries {
    pub(super) fn new(group: &OriginalFunding) -> Self {
        Self {
            active: group.members.iter().map(|m| m.key.clone()).collect(),
            gaps: BTreeMap::new(),
        }
    }

    /// A change can restore known accounts or remove members, never swap them.
    /// Only contributors still in the current group may have been readmitted.
    /// Repeated disappearance of a single contributor requires its own review.
    pub(super) fn observe(
        &mut self,
        added: Vec<Member>,
        removed: Vec<Member>,
        steps_back: usize,
        paid_close: i64,
    ) -> Result<Vec<Member>> {
        if !added.is_empty() && !removed.is_empty() {
            return Err(reset_required());
        }
        for member in added {
            if !self.active.contains(&member.key) || self.gaps.contains_key(&member.key) {
                return Err(reset_required());
            }
            self.gaps.insert(
                member.key.clone(),
                Gap {
                    restored: member,
                    joined: steps_back,
                    left: None,
                },
            );
        }
        let mut missing = Vec::new();
        for mut member in removed {
            if !self.active.contains(&member.key) {
                missing.push(member);
                continue;
            }
            let gap = self.gaps.get_mut(&member.key).ok_or_else(reset_required)?;
            if gap.left.is_some() || steps_back <= gap.joined {
                return Err(reset_required());
            }
            if member.opening.is_some() {
                member.restore_inactive(paid_close)?;
            }
            // Member equality covers the original verified login, its account
            // policy, signed ceiling and the entire opening payment ancestry.
            if gap.restored != member {
                return Err(reset_required());
            }
            gap.left = Some(steps_back);
        }
        Ok(missing)
    }

    pub(super) fn complete(&self) -> bool {
        self.gaps.values().all(|gap| gap.left.is_some())
    }

    pub(super) fn describe(
        &self,
        s: &OrchestrationStore,
        run: &str,
        now: i64,
        periods: &mut [MembershipStep],
    ) -> Result<()> {
        if self.gaps.is_empty() || !self.complete() {
            return Err(reset_required());
        }
        let keys = self
            .gaps
            .keys()
            .map(String::as_str)
            .collect::<BTreeSet<_>>();
        let mut proofs = witnesses(s, run, &keys, now)?;
        let mut names = BTreeSet::new();
        for (key, gap) in &self.gaps {
            let (identity, _) = proofs.remove(key).ok_or_else(reset_required)?;
            let account_alias = identity.account_alias(s.generation());
            if !names.insert(account_alias.clone()) {
                return Err(reset_required());
            }
            let step = periods.get_mut(gap.joined - 1).ok_or_else(reset_required)?;
            step.rejoined.get_or_insert_with(Vec::new).push(Reentry {
                account_alias,
                left_steps_back: gap.left.ok_or_else(reset_required)?,
            });
        }
        for period in periods {
            if let Some(ref mut accounts) = period.rejoined {
                if period.before + accounts.len() != period.after {
                    return Err(reset_required());
                }
                accounts.sort_by(|a, b| a.account_alias.cmp(&b.account_alias));
            }
        }
        Ok(())
    }
}
