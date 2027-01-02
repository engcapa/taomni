//! A later approval may restore part of a previously reduced roster. Walk
//! backwards from today's payers, requiring the very same funding record on
//! either side of every absence. A new login cannot fill a vacancy.
use super::*;

impl Readmission {
    // Use the same limits when parsing the owner's choice, rebuilding
    // the original group and preparing the full consent list. A strict
    // series needs one distinct missing member per reduction. An interval
    // may also contain unchanged rosters or verified earlier returns.
    pub(in crate::orchestration) fn review_depth(self, active: usize) -> Option<usize> {
        if !(1..=6).contains(&active) {
            return None;
        }
        match self {
            Self::Single(_) => Some(1),
            Self::Group if active < 6 => Some(1),
            Self::SingleGap(n) if (2..=MAX_REVIEW_PERIODS).contains(&n) => Some(n),
            Self::Remaining(n) if active >= 2 && (2..=MAX_REVIEW_PERIODS).contains(&n) => Some(n),
            Self::Staggered(n) if active >= 2 && (3..=MAX_REVIEW_PERIODS).contains(&n) => Some(n),
            Self::Replacement {
                kind: Retirement::Unused | Retirement::Inactive,
                history,
                ..
            } if active >= 2 => match history {
                ReplacementHistory::LastClose => Some(1),
                ReplacementHistory::SingleExit(n) | ReplacementHistory::JointExit(n) => {
                    (2..=MAX_REVIEW_PERIODS).contains(&n).then_some(n)
                }
            },
            Self::Series(n) if (2..=7 - active).contains(&n) => Some(n),
            Self::Window(n) if active < 6 && (2..=MAX_REVIEW_PERIODS).contains(&n) => Some(n),
            Self::Rejoined(n)
                if (2..=5).contains(&active) && (2..=MAX_REVIEW_PERIODS).contains(&n) =>
            {
                Some(n)
            }
            Self::Repeated(n) if active >= 2 && (4..=MAX_REVIEW_PERIODS).contains(&n) => Some(n),
            Self::Absent(n) if (3..=MAX_REVIEW_PERIODS).contains(&n) => Some(n),
            _ => None,
        }
    }
}

struct Gap {
    restored: Member,
    joined: usize,
    left: Option<usize>,
    inherited: bool,
}

pub(super) struct Reentries {
    active: BTreeSet<String>,
    gaps: BTreeMap<String, Vec<Gap>>,
    repeated: bool,
    // The first removal seen on a backwards walk is today's only
    // candidate. Earlier removals must close a matching historical gap.
    latest: BTreeMap<String, usize>,
    absent: bool,
}

impl Reentries {
    pub(super) fn new(group: &OriginalFunding, repeated: bool) -> Self {
        Self {
            active: group.members.iter().map(|m| m.key.clone()).collect(),
            gaps: BTreeMap::new(),
            repeated,
            latest: BTreeMap::new(),
            absent: false,
        }
    }

    pub(super) fn for_review(group: &OriginalFunding, mode: Readmission) -> Self {
        let absent = matches!(mode, Readmission::Absent(_));
        let mut state = Self::new(group, absent || matches!(mode, Readmission::Repeated(_)));
        state.absent = absent;
        state
    }

    // A lone missing account must have left with a current payer whose
    // first return and later absence are both in this exact review.
    pub(super) fn shares_initial_exit(&self, depth: usize) -> bool {
        self.repeated
            && !self.absent
            && self.gaps.values().any(|episodes| {
                episodes.len() > 1 && episodes.last().is_some_and(|gap| gap.left == Some(depth))
            })
    }

    /// A change can restore known accounts or remove members, never swap them.
    /// Older choices still require current membership. The separate history
    /// also accepts a proven, strictly later departure in this same window.
    pub(super) fn observe(
        &mut self,
        added: Vec<Member>,
        removed: Vec<Member>,
        steps_back: usize,
        paid_close: i64,
    ) -> Result<Vec<Member>> {
        self.observe_history(added, removed, steps_back, paid_close, self.absent)
    }

    fn observe_history(
        &mut self,
        added: Vec<Member>,
        removed: Vec<Member>,
        steps_back: usize,
        paid_close: i64,
        check_inherited: bool,
    ) -> Result<Vec<Member>> {
        if !added.is_empty() && !removed.is_empty() {
            return Err(reset_required());
        }
        for member in added {
            if !self.active.contains(&member.key)
                && (!self.absent
                    || self
                        .latest
                        .get(&member.key)
                        .is_none_or(|exit| *exit >= steps_back))
            {
                return Err(reset_required());
            }
            // Going backwards, a second return has to precede the exit
            // already matched to the most recent return of this same key.
            // Do not broaden an ordinary one-absence review.
            let episodes = self.gaps.entry(member.key.clone()).or_default();
            if let Some(later) = episodes.last()
                && (!self.repeated || later.left.is_none_or(|left| steps_back <= left))
            {
                return Err(reset_required());
            }
            episodes.push(Gap {
                restored: member,
                joined: steps_back,
                left: None,
                inherited: false,
            });
        }
        let mut missing = Vec::new();
        for mut member in removed {
            if !self.active.contains(&member.key) && !self.latest.contains_key(&member.key) {
                if self.absent {
                    self.latest.insert(member.key.clone(), steps_back);
                }
                missing.push(member);
                continue;
            }
            let gap = self
                .gaps
                .get_mut(&member.key)
                .and_then(|gaps| gaps.last_mut())
                .ok_or_else(reset_required)?;
            if gap.left.is_some() || steps_back <= gap.joined {
                return Err(reset_required());
            }
            if member.opening.is_some() {
                if check_inherited {
                    gap.inherited = member.restore_from_history(paid_close)?;
                } else {
                    member.restore_inactive(paid_close)?;
                }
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

    /// Attribution walks back from the grant of one particular charge. A
    /// different contributor may be absent in that intermediate grant even
    /// though they have since returned. Their first proven departure makes
    /// them eligible for earlier gap matching, never for a new allocation.
    /// The ordinary offer path still only recognizes current contributors.
    pub(super) fn observe_charge(
        &mut self,
        added: Vec<Member>,
        removed: Vec<Member>,
        steps_back: usize,
        paid_close: i64,
    ) -> Result<Vec<Member>> {
        // A matched gap may carry an earlier debit through a return with
        // no intervening payment. complete() still requires its original
        // non-carried exit. This path cannot propose any future member.
        let departed = self.observe_history(added, removed, steps_back, paid_close, true)?;
        self.active
            .extend(departed.iter().map(|member| member.key.clone()));
        if self.active.len() > 7 {
            return Err(reset_required());
        }
        Ok(departed)
    }

    pub(super) fn complete(&self) -> bool {
        self.gaps.values().all(|episodes| {
            episodes.iter().all(|gap| gap.left.is_some())
                && episodes.last().is_some_and(|oldest| !oldest.inherited)
        })
    }

    pub(super) fn restore_candidate(&self, candidate: &mut Member, paid_close: i64) -> Result<()> {
        // The latest departure can itself carry an opening from the last
        // return. The intervening paid ancestry is checked by predecessor().
        if candidate.opening.is_some()
            && candidate.restore_from_history(paid_close)?
            && !self.gaps.contains_key(&candidate.key)
        {
            return Err(reset_required());
        }
        Ok(())
    }

    pub(super) fn describe(
        &self,
        s: &OrchestrationStore,
        run: &str,
        now: i64,
        periods: &mut [MembershipStep],
    ) -> Result<()> {
        let has_repeat = self.gaps.values().any(|entries| entries.len() > 1);
        let missing_returned = self.gaps.keys().any(|key| self.latest.contains_key(key));
        if self.gaps.is_empty()
            || !self.complete()
            || (self.absent && !missing_returned)
            || (!self.absent && has_repeat != self.repeated)
        {
            return Err(reset_required());
        }
        let keys = self
            .gaps
            .keys()
            .map(String::as_str)
            .collect::<BTreeSet<_>>();
        let mut proofs = witnesses(s, run, &keys, now)?;
        let mut names = BTreeSet::new();
        for (key, episodes) in &self.gaps {
            let (identity, _) = proofs.remove(key).ok_or_else(reset_required)?;
            let account_alias = identity.account_alias(s.generation());
            if !names.insert(account_alias.clone()) {
                return Err(reset_required());
            }
            for gap in episodes {
                let step = periods.get_mut(gap.joined - 1).ok_or_else(reset_required)?;
                let left_steps_back = gap.left.ok_or_else(reset_required)?;
                if self.absent {
                    step.past_returns
                        .get_or_insert_with(Vec::new)
                        .push(PastReturn {
                            account_alias: account_alias.clone(),
                            left_steps_back,
                            latest_exit: self.latest.get(key).copied(),
                        });
                } else {
                    step.rejoined.get_or_insert_with(Vec::new).push(Reentry {
                        account_alias: account_alias.clone(),
                        left_steps_back,
                    });
                }
            }
        }
        for period in periods {
            if let Some(ref mut accounts) = period.past_returns {
                if !self.absent || period.before + accounts.len() != period.after {
                    return Err(reset_required());
                }
                accounts.sort_by(|a, b| a.account_alias.cmp(&b.account_alias));
            }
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
