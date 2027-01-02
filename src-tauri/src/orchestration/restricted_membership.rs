//! Reject malformed renewal timelines before processing consent. Positional
//! validation here supplements exact comparison with the original records.
//! Periods are numbered from 1, counting back from the most recent approval.
use super::{MAX_REVIEW_PERIODS, MembershipStep, PastReturn, Reentry};
use serde::Deserialize;
use std::collections::BTreeMap;

pub(super) fn present_latest_exit<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<usize>, D::Error> {
    let step = usize::deserialize(d)?;
    if !(1..=MAX_REVIEW_PERIODS - 2).contains(&step) {
        return Err(serde::de::Error::custom(
            "invalid last departure in a renewal history",
        ));
    }
    Ok(Some(step))
}

pub(super) fn present_past_returns<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Vec<PastReturn>>, D::Error> {
    let entries = Vec::<PastReturn>::deserialize(d)?;
    if !(1..=6).contains(&entries.len())
        || entries.iter().any(|e| {
            !(2..=MAX_REVIEW_PERIODS).contains(&e.left_steps_back)
                || e.latest_exit
                    .is_some_and(|last| last + 1 >= e.left_steps_back)
        })
        || entries
            .windows(2)
            .any(|pair| pair[0].account_alias >= pair[1].account_alias)
    {
        return Err(serde::de::Error::custom("invalid ordered payer returns"));
    }
    Ok(Some(entries))
}

pub(super) fn present_reentries<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Vec<Reentry>>, D::Error> {
    let members = Vec::<Reentry>::deserialize(d)?;
    // A seven-person roster can retain one payer and restore five while
    // leaving one person for a later, separately approved final return.
    if !(1..=5).contains(&members.len()) {
        return Err(serde::de::Error::custom(
            "expected one to five returning payers",
        ));
    }
    Ok(Some(members))
}

pub(super) fn present_periods<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Vec<MembershipStep>>, D::Error> {
    let steps = Vec::<MembershipStep>::deserialize(d)?;
    if !valid_steps(&steps) {
        return Err(serde::de::Error::custom("invalid renewal timeline"));
    }
    Ok(Some(steps))
}

fn valid_steps(steps: &[MembershipStep]) -> bool {
    if !(2..=MAX_REVIEW_PERIODS).contains(&steps.len()) {
        return false;
    }
    let absent = steps.iter().any(|step| step.past_returns.is_some());
    let mut missing = false;
    let mut exits = BTreeMap::new();
    let mut required_exits = [0; MAX_REVIEW_PERIODS];
    for (index, step) in steps.iter().enumerate() {
        if !(1..=7).contains(&step.before)
            || !(1..=7).contains(&step.after)
            || step.closed_at_ms <= 0
            || step.closed_at_ms > step.approved_at_ms
            || (index > 0
                && (step.after != steps[index - 1].before
                    || step.approved_at_ms >= steps[index - 1].closed_at_ms))
            || (absent && step.rejoined.is_some())
            || step.before.saturating_sub(step.after) < required_exits[index]
        {
            return false;
        }
        let mut last = "";
        let mut bind = |alias: &str, left: usize, latest: Option<usize>| {
            if alias.len() != 16
                || !alias
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                || left > steps.len()
                || left <= index + 1
                || latest.is_some_and(|n| {
                    n == 0 || n >= index + 1 || steps[n - 1].before <= steps[n - 1].after
                })
            {
                return false;
            }
            if let Some((recent, original)) = exits.insert(alias.to_owned(), (left, latest)) {
                if recent >= index + 1 || original != latest {
                    return false;
                }
            } else if let Some(n) = latest {
                // A still-absent contributor occupies just one slot at the
                // most recent departure, no matter how many older returns.
                required_exits[n - 1] += 1;
                if required_exits[n - 1] > steps[n - 1].before - steps[n - 1].after {
                    return false;
                }
            }
            required_exits[left - 1] += 1;
            missing |= latest.is_some();
            true
        };
        if let Some(entries) = &step.past_returns {
            if step.before + entries.len() != step.after
                || !entries
                    .iter()
                    .all(|e| bind(&e.account_alias, e.left_steps_back, e.latest_exit))
            {
                return false;
            }
        } else if let Some(entries) = &step.rejoined {
            if step.before + entries.len() != step.after {
                return false;
            }
            for entry in entries {
                if entry.account_alias.as_str() <= last
                    || !bind(&entry.account_alias, entry.left_steps_back, None)
                {
                    return false;
                }
                last = &entry.account_alias;
            }
        } else if step.before < step.after {
            return false;
        }
    }
    // A return without a later departure claims one place on today's
    // roster. Count distinct aliases across all episodes, not just the
    // largest group that returned in any one period.
    let still_present = exits
        .values()
        .filter(|(_, latest)| latest.is_none())
        .count();
    (!absent || missing) && still_present <= steps[0].after
}

#[cfg(test)]
mod tests {
    use super::present_periods;
    use serde_json::{Value, json};

    fn approval(n: i64, before: usize, after: usize) -> Value {
        json!({"closedAtMs": 900 - n * 100, "approvedAtMs": 901 - n * 100, "before": before, "after": after})
    }

    fn returned(id: &str, left: usize) -> Value {
        json!({"accountAlias": id.repeat(16), "leftStepsBack": left})
    }

    #[test]
    fn r2731_surviving_returns_must_fit_the_current_roster() {
        let mut periods = json!([approval(1, 3, 1), approval(2, 1, 3), approval(3, 3, 1)]);
        periods[1]["rejoined"] = json!([returned("a", 3), returned("b", 3)]);
        assert!(present_periods(periods.clone()).is_err());
        periods[0]["after"] = json!(2);
        assert!(present_periods(periods).is_ok());
    }

    #[test]
    fn r2732_an_alias_with_several_absences_counts_only_once() {
        let mut periods = json!([
            approval(1, 2, 1),
            approval(2, 1, 2),
            approval(3, 2, 1),
            approval(4, 1, 2),
            approval(5, 2, 1)
        ]);
        periods[1]["rejoined"] = json!([returned("a", 3)]);
        periods[3]["rejoined"] = json!([returned("a", 5)]);
        assert!(present_periods(periods.clone()).is_ok());
        periods[3]["rejoined"][0] = returned("b", 5);
        assert!(present_periods(periods).is_err());
    }

    #[test]
    fn r2733_only_a_proven_later_departure_releases_a_current_slot() {
        let mut periods = json!([approval(1, 4, 1), approval(2, 1, 4), approval(3, 4, 1)]);
        periods[1]["pastReturns"] = json!([returned("a", 3), returned("b", 3), returned("c", 3)]);
        periods[1]["pastReturns"][0]["latestExit"] = json!(1);
        assert!(present_periods(periods.clone()).is_err());
        periods[1]["pastReturns"][1]["latestExit"] = json!(1);
        assert!(present_periods(periods).is_ok());
    }
}
