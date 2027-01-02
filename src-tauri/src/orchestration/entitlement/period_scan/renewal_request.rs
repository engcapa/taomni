//! Typed renewal wire contract. Keep an absent field distinct from an
//! explicit null, false, or confirmation of a different retirement.
use super::{Consent, Offer, Previous, Result, Retirement, Terms};
use crate::orchestration::budget_cycles::restricted::{
    MAX_REVIEW_PERIODS, Readmission, ReplacementHistory,
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(in crate::orchestration::billing_receipts::entitlement) enum Operation {
    Begin {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        terms: Terms,
    },
    Recheck {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
        terms: Terms,
    },
    RecheckUnused {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
        previous_accounts: usize,
        terms: Terms,
    },
    RecheckInactive {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
        previous_accounts: usize,
        terms: Terms,
    },
    RecheckLapsed {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
        previous_accounts: usize,
        terms: Terms,
    },
    ReplacePayer {
        #[serde(default, deserialize_with = "present_review_periods")]
        replacement_gap_periods: Option<usize>,
        #[serde(default, deserialize_with = "present_review_periods")]
        replacement_remaining_periods: Option<usize>,
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
        previous_accounts: usize,
        exiting_accounts: [String; 1],
        readmit: Retirement,
        terms: Terms,
    },
    ReadmitUnused {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
        previous_accounts: usize,
        terms: Terms,
    },
    ReadmitInactive {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
        previous_accounts: usize,
        terms: Terms,
    },
    ReadmitGroup {
        #[serde(default, deserialize_with = "present_reductions")]
        reductions: Option<usize>,
        #[serde(default, deserialize_with = "present_review_periods")]
        reviewed_periods: Option<usize>,
        #[serde(default, deserialize_with = "present_review_periods")]
        single_gap_periods: Option<usize>,
        #[serde(default, deserialize_with = "present_review_periods")]
        remaining_periods: Option<usize>,
        #[serde(default, deserialize_with = "present_extended_periods")]
        staggered_periods: Option<usize>,
        #[serde(default, deserialize_with = "present_review_periods")]
        rejoined_periods: Option<usize>,
        #[serde(default, deserialize_with = "present_review_periods")]
        repeated_periods: Option<usize>,
        #[serde(default, deserialize_with = "present_extended_periods")]
        absent_periods: Option<usize>,
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
        previous_accounts: usize,
        terms: Terms,
    },
    RecheckGroup {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
        previous_accounts: usize,
        terms: Terms,
    },
    RecheckMixed {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
        previous_accounts: usize,
        exiting_accounts: Vec<String>,
        retire: Retirement,
        terms: Terms,
    },
    RecheckExpiredRoster {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
        previous_accounts: usize,
        #[serde(default, deserialize_with = "super::super::joint::include_ended")]
        include_ended_subscriptions: Option<bool>,
        exiting_accounts: Vec<String>,
        #[serde(default, deserialize_with = "present_exits")]
        voluntary_payers: Option<Vec<String>>,
        retire: Retirement,
        terms: Terms,
    },
    RecheckExpiredPayers {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
        previous_accounts: usize,
        #[serde(default, deserialize_with = "super::super::joint::include_ended")]
        include_ended_subscriptions: Option<bool>,
        exiting_accounts: Vec<String>,
        #[serde(default, deserialize_with = "present_exits")]
        voluntary_payers: Option<Vec<String>>,
        terms: Terms,
    },
    RecheckSubset {
        run_id: String,
        scope_key: String,
        renewal_review: String,
        previous_funding: String,
        previous_accounts: usize,
        exiting_accounts: Vec<String>,
        terms: Terms,
    },
    NarrowReadmission {
        ticket: String,
        review: String,
        readmitted_accounts: Vec<String>,
    },
    Advance {
        ticket: String,
        checked: usize,
    },
    Cancel {
        ticket: String,
    },
    Confirm {
        ticket: String,
        review: String,
        scope_key: String,
        renewal_review: String,
        terms: Terms,
        #[serde(default, deserialize_with = "present_review")]
        previous_funding: Option<String>,
        #[serde(default, deserialize_with = "present_count")]
        previous_accounts: Option<usize>,
        #[serde(default, deserialize_with = "present_exits")]
        exiting_accounts: Option<Vec<String>>,
        #[serde(default, deserialize_with = "present_exits")]
        voluntary_payers: Option<Vec<String>>,
        #[serde(default, deserialize_with = "present_exits")]
        ended_payers: Option<Vec<String>>,
        #[serde(default, deserialize_with = "explicit_retirement")]
        retire_unused: Option<bool>,
        #[serde(default, deserialize_with = "explicit_retirement")]
        retire_inactive: Option<bool>,
        #[serde(default, deserialize_with = "explicit_retirement")]
        retire_lapsed: Option<bool>,
        #[serde(default, deserialize_with = "explicit_retirement")]
        retire_expired_payers: Option<bool>,
        #[serde(default, deserialize_with = "explicit_retirement")]
        combined_exit: Option<bool>,
        #[serde(default, deserialize_with = "present_review")]
        readmitted_account: Option<String>,
        #[serde(default, deserialize_with = "present_review_periods")]
        replacement_gap_periods: Option<usize>,
        #[serde(default, deserialize_with = "present_review_periods")]
        replacement_remaining_periods: Option<usize>,
        #[serde(default, deserialize_with = "present_exits")]
        readmitted_accounts: Option<Vec<String>>,
        #[serde(default, deserialize_with = "present_review")]
        group_review: Option<String>,
        #[serde(default, deserialize_with = "present_reductions")]
        reductions: Option<usize>,
        #[serde(default, deserialize_with = "present_review_periods")]
        reviewed_periods: Option<usize>,
        #[serde(default, deserialize_with = "present_review_periods")]
        single_gap_periods: Option<usize>,
        #[serde(default, deserialize_with = "present_review_periods")]
        remaining_periods: Option<usize>,
        #[serde(default, deserialize_with = "present_extended_periods")]
        staggered_periods: Option<usize>,
        #[serde(default, deserialize_with = "present_review_periods")]
        rejoined_periods: Option<usize>,
        #[serde(default, deserialize_with = "present_review_periods")]
        repeated_periods: Option<usize>,
        #[serde(default, deserialize_with = "present_extended_periods")]
        absent_periods: Option<usize>,
        consents: Vec<Consent>,
        confirmed: bool,
        restrict_dispatch: bool,
    },
}

// An explicitly null approval must not be treated as a new review.
fn present_review<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<String>, D::Error> {
    String::deserialize(d).map(Some)
}

fn explicit_retirement<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<bool>, D::Error> {
    if bool::deserialize(d)? {
        Ok(Some(true))
    } else {
        Err(serde::de::Error::custom("expected explicit retirement"))
    }
}

fn present_exits<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Vec<String>>, D::Error> {
    Vec::<String>::deserialize(d).map(Some)
}

fn present_reductions<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<usize>, D::Error> {
    let count = usize::deserialize(d)?;
    if !(2..=6).contains(&count) {
        return Err(serde::de::Error::custom(
            "expected two to six consecutive decisions",
        ));
    }
    Ok(Some(count))
}

fn present_review_periods<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<usize>, D::Error> {
    let count = usize::deserialize(d)?;
    if !(2..=MAX_REVIEW_PERIODS).contains(&count) {
        return Err(serde::de::Error::custom(
            "invalid number of renewal approvals",
        ));
    }
    Ok(Some(count))
}

fn present_extended_periods<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<usize>, D::Error> {
    let count = usize::deserialize(d)?;
    if !(3..=MAX_REVIEW_PERIODS).contains(&count) {
        return Err(serde::de::Error::custom("invalid extended renewal count"));
    }
    Ok(Some(count))
}

fn present_count<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<usize>, D::Error> {
    let number = usize::deserialize(d)?;
    if !(2..=7).contains(&number) {
        return Err(serde::de::Error::custom(
            "expected two to seven original payers",
        ));
    }
    Ok(Some(number))
}

impl Operation {
    pub(super) fn previous(&self) -> Result<Option<Previous>> {
        Ok(match self {
            Operation::Recheck {
                previous_funding, ..
            } => Some(Previous::confirmed(previous_funding, None)?),
            Operation::RecheckMixed {
                previous_funding,
                previous_accounts,
                exiting_accounts,
                retire,
                ..
            } => Some(Previous::combined(
                previous_funding,
                *previous_accounts,
                exiting_accounts,
                *retire,
            )?),
            Operation::RecheckExpiredRoster {
                previous_funding,
                previous_accounts,
                include_ended_subscriptions,
                exiting_accounts,
                voluntary_payers,
                retire,
                ..
            } => Some(
                Previous::expired_roster(
                    previous_funding,
                    *previous_accounts,
                    Some((exiting_accounts, *retire)),
                )?
                .with_voluntary(voluntary_payers.as_deref())?
                .signed_ends(*include_ended_subscriptions)?,
            ),
            Operation::RecheckExpiredPayers {
                previous_funding,
                previous_accounts,
                include_ended_subscriptions,
                exiting_accounts,
                voluntary_payers,
                ..
            } => Some(
                Previous::expired_payers(
                    previous_funding,
                    *previous_accounts,
                    Some(exiting_accounts),
                )?
                .with_voluntary(voluntary_payers.as_deref())?
                .signed_ends(*include_ended_subscriptions)?,
            ),
            Operation::ReplacePayer {
                previous_funding,
                previous_accounts,
                exiting_accounts,
                readmit,
                replacement_gap_periods,
                replacement_remaining_periods,
                ..
            } => {
                // One paying member must stay. A joint departure with
                // partial returns needs its own explicit history.
                if !(2..=6).contains(previous_accounts) || *readmit == Retirement::Lapsed {
                    return Err(super::invalid());
                }
                let mut previous =
                    Previous::narrower(previous_funding, *previous_accounts, exiting_accounts)?;
                previous.readmit = Some(Readmission::Replacement {
                    kind: *readmit,
                    history: match (*replacement_gap_periods, *replacement_remaining_periods) {
                        (None, None) => ReplacementHistory::LastClose,
                        (Some(n), None) => ReplacementHistory::SingleExit(n),
                        (None, Some(n)) => ReplacementHistory::JointExit(n),
                        (Some(_), Some(_)) => return Err(super::invalid()),
                    },
                    leaving: exiting_accounts[0]
                        .as_bytes()
                        .try_into()
                        .map_err(|_| super::invalid())?,
                });
                Some(previous)
            }
            Operation::RecheckSubset {
                previous_funding,
                previous_accounts,
                exiting_accounts,
                ..
            } => Some(Previous::narrower(
                previous_funding,
                *previous_accounts,
                exiting_accounts,
            )?),
            Operation::RecheckUnused {
                previous_funding,
                previous_accounts,
                ..
            } => Some(Previous::remove_unused(
                previous_funding,
                *previous_accounts,
            )?),
            Operation::RecheckInactive {
                previous_funding,
                previous_accounts,
                ..
            } => Some(Previous::remove_inactive(
                previous_funding,
                *previous_accounts,
            )?),
            Operation::RecheckLapsed {
                previous_funding,
                previous_accounts,
                ..
            } => Some(Previous::remove_lapsed(
                previous_funding,
                *previous_accounts,
            )?),
            Operation::ReadmitUnused {
                previous_funding,
                previous_accounts,
                ..
            }
            | Operation::ReadmitInactive {
                previous_funding,
                previous_accounts,
                ..
            }
            | Operation::ReadmitGroup {
                previous_funding,
                previous_accounts,
                ..
            } => {
                if !(1..=6).contains(previous_accounts) {
                    return Err(super::invalid());
                }
                let mut previous = Previous::confirmed(
                    previous_funding,
                    (*previous_accounts > 1).then_some(*previous_accounts),
                )?;
                let mode = match self {
                    Operation::ReadmitGroup {
                        reductions,
                        single_gap_periods,
                        reviewed_periods,
                        rejoined_periods,
                        repeated_periods,
                        absent_periods,
                        remaining_periods,
                        staggered_periods,
                        ..
                    } => {
                        let mut choices = [
                            reductions.map(Readmission::Series),
                            single_gap_periods.map(Readmission::SingleGap),
                            reviewed_periods.map(Readmission::Window),
                            rejoined_periods.map(Readmission::Rejoined),
                            repeated_periods.map(Readmission::Repeated),
                            absent_periods.map(Readmission::Absent),
                            remaining_periods.map(Readmission::Remaining),
                            staggered_periods.map(Readmission::Staggered),
                        ]
                        .into_iter()
                        .flatten();
                        let mode = choices.next().unwrap_or(Readmission::Group);
                        if choices.next().is_some() {
                            return Err(super::invalid());
                        }
                        mode
                    }
                    Operation::ReadmitInactive { .. } => Readmission::Single(Retirement::Inactive),
                    Operation::ReadmitUnused { .. } => Readmission::Single(Retirement::Unused),
                    _ => return Err(super::invalid()),
                };
                mode.review_depth(*previous_accounts)
                    .ok_or_else(super::invalid)?;
                previous.readmit = Some(mode);
                Some(previous)
            }
            Operation::RecheckGroup {
                previous_funding,
                previous_accounts,
                ..
            } => Some(Previous::confirmed(
                previous_funding,
                Some(*previous_accounts),
            )?),
            _ => None,
        })
    }
}

impl Offer {
    pub(super) fn approved(&self, op: &Operation) -> bool {
        let Operation::Confirm {
            scope_key,
            renewal_review,
            terms,
            consents,
            confirmed: true,
            restrict_dispatch: true,
            review,
            previous_funding,
            previous_accounts,
            exiting_accounts,
            voluntary_payers,
            ended_payers,
            retire_unused,
            retire_inactive,
            retire_lapsed,
            retire_expired_payers,
            combined_exit,
            readmitted_account,
            replacement_gap_periods,
            replacement_remaining_periods,
            readmitted_accounts,
            group_review,
            reductions,
            single_gap_periods,
            remaining_periods,
            staggered_periods,
            reviewed_periods,
            rejoined_periods,
            repeated_periods,
            absent_periods,
            ..
        } = op
        else {
            return false;
        };
        let previous = self.predecessor.as_ref();
        let retire = previous.and_then(Previous::retirement);
        self.returning
            .confirms(readmitted_account.as_ref(), readmitted_accounts.as_deref())
            && self.returning.parent_review() == group_review.as_deref()
            && self.returning.reductions() == *reductions
            && self.returning.single_gap_periods() == *single_gap_periods
            && self.returning.remaining_periods() == *remaining_periods
            && self.returning.staggered_periods() == *staggered_periods
            && self.returning.replacement_gap_periods() == *replacement_gap_periods
            && self.returning.replacement_remaining_periods() == *replacement_remaining_periods
            && self.returning.reviewed_periods() == *reviewed_periods
            && self.returning.rejoined_periods() == *rejoined_periods
            && self.returning.repeated_periods() == *repeated_periods
            && self.returning.absent_periods() == *absent_periods
            && retire.is_some() == !self.unused.is_empty()
            && previous_funding.as_ref() == previous.map(|p| &p.review)
            && *previous_accounts == previous.and_then(Previous::group)
            && *retire_unused == (retire == Some(Retirement::Unused)).then_some(true)
            && *retire_inactive == (retire == Some(Retirement::Inactive)).then_some(true)
            && *retire_lapsed == (retire == Some(Retirement::Lapsed)).then_some(true)
            && *retire_expired_payers == previous.is_some_and(|p| p.paid_expiry).then_some(true)
            && exiting_accounts.as_ref() == previous.and_then(Previous::exits)
            && voluntary_payers.as_ref() == previous.and_then(Previous::voluntary)
            && ended_payers.as_ref() == self.ended.as_ref()
            && *combined_exit == (retire.is_some() && exiting_accounts.is_some()).then_some(true)
            && scope_key == &self.intent.scope
            && renewal_review == &self.intent.renewal
            && terms == &self.terms
            && consents == &self.consents
            && review == &self.review
    }
}
