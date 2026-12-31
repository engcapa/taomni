//! Reconfirming a group is distinct from comparing independent accounts.
//! Bind the expected population at the start of each scan. The single
//! account contract never interprets a group as a one-payer continuation.
use super::{Funding, Result, changed, invalid, limits};
use crate::orchestration::budget_cycles::restricted::Readmission;
use crate::orchestration::{budget_cycles::restricted::OriginalFunding, store::OrchestrationStore};
use serde_json::{Value, json};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Previous {
    pub(super) review: String,
    count: usize,
    exits: Option<Vec<String>>,
    voluntary: Option<Vec<String>>,
    retirement: Option<Retirement>,
    pub(super) paid_expiry: bool,
    pub(super) signed_ends: bool,
    // Read-only discovery computes the absent class from the original
    // member evidence. The second, independent scan must name that class.
    expired_roster: bool,
    pub(super) readmit: Option<Readmission>,
}

pub(in crate::orchestration::billing_receipts::entitlement) use crate::orchestration::budget_cycles::restricted::Retirement;

pub(super) fn account_field(kind: Retirement) -> &'static str {
    match kind {
        Retirement::Inactive => "inactiveAccounts",
        Retirement::Unused => "unusedAccounts",
        Retirement::Lapsed => "lapsedAccounts",
    }
}

pub(super) fn include_ended<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<bool>, D::Error> {
    if <bool as serde::Deserialize>::deserialize(d)? {
        Ok(Some(true))
    } else {
        Err(serde::de::Error::custom(
            "expected explicit acknowledgement of closed subscriptions",
        ))
    }
}

impl Previous {
    pub(super) fn confirmed(review: &str, group: Option<usize>) -> Result<Self> {
        if review.len() != 64
            || !review
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
            || group.is_some_and(|count| !(2..=7).contains(&count))
        {
            return Err(invalid());
        }
        Ok(Self {
            review: review.to_owned(),
            count: group.unwrap_or(1),
            exits: None,
            voluntary: None,
            retirement: None,
            paid_expiry: false,
            signed_ends: false,
            expired_roster: false,
            readmit: None,
        })
    }

    pub(super) fn group(&self) -> Option<usize> {
        (self.count > 1).then_some(self.count)
    }

    // An exit is a new decision for the next period only. The original
    // number of payers remains mandatory throughout the closing scan.
    pub(super) fn narrower(review: &str, count: usize, exits: &[String]) -> Result<Self> {
        let mut prior = Self::confirmed(review, Some(count))?;
        if exits.is_empty()
            || exits.len() >= count
            || exits.windows(2).any(|pair| pair[0] >= pair[1])
            || exits.iter().any(|alias| {
                alias.len() != 16
                    || !alias
                        .bytes()
                        .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
            })
        {
            return Err(invalid());
        }
        prior.exits = Some(exits.to_vec());
        Ok(prior)
    }

    // At least one current payer must continue. An account absent
    // from this period is verified independently, never by its alias.
    pub(super) fn combined(
        review: &str,
        count: usize,
        exits: &[String],
        retire: Retirement,
    ) -> Result<Self> {
        let mut prior = Self::narrower(review, count, exits)?;
        if count < 3 || exits.len() >= count - 1 {
            return Err(invalid());
        }
        prior.retirement = Some(retire);
        Ok(prior)
    }

    pub(super) fn remove_unused(review: &str, count: usize) -> Result<Self> {
        let mut prior = Self::confirmed(review, Some(count))?;
        prior.retirement = Some(Retirement::Unused);
        Ok(prior)
    }

    // All closing payments are required. Read-only discovery has
    // no selected list. A writer must supply exactly the expired set.
    pub(super) fn expired_payers(
        review: &str,
        count: usize,
        exits: Option<&[String]>,
    ) -> Result<Self> {
        let mut prior = match exits {
            Some(ids) => Self::narrower(review, count, ids)?,
            None => Self::confirmed(review, Some(count))?,
        };
        prior.paid_expiry = true;
        Ok(prior)
    }

    pub(super) fn expired_roster(
        review: &str,
        count: usize,
        choice: Option<(&[String], Retirement)>,
    ) -> Result<Self> {
        if count < 3 {
            return Err(invalid());
        }
        let mut prior = match choice {
            None => Self::confirmed(review, Some(count))?,
            Some((aliases, kind)) => Self::combined(review, count, aliases, kind)?,
        };
        prior.paid_expiry = true;
        prior.expired_roster = true;
        Ok(prior)
    }

    // A voluntary departure from an otherwise valid personal grant is
    // distinct from a mandatory expiry. Both lists are exact and ordered.
    pub(super) fn with_voluntary(mut self, selected: Option<&[String]>) -> Result<Self> {
        let Some(voluntary) = selected else {
            return Ok(self);
        };
        let leaving = self.exits.as_ref().ok_or_else(invalid)?;
        if !self.paid_expiry
            || voluntary.is_empty()
            || voluntary.len() >= leaving.len()
            || voluntary.windows(2).any(|p| p[0] >= p[1])
            || voluntary.iter().any(|alias| !leaving.contains(alias))
        {
            return Err(invalid());
        }
        self.voluntary = Some(voluntary.to_vec());
        Ok(self)
    }

    pub(super) fn voluntary(&self) -> Option<&Vec<String>> {
        self.voluntary.as_ref()
    }

    pub(super) fn forced(&self, alias: &str) -> bool {
        self.paid_expiry
            && self.leaving(alias)
            && self
                .voluntary
                .as_ref()
                .is_none_or(|entries| !entries.iter().any(|v| v == alias))
    }

    pub(super) fn signed_ends(mut self, include: Option<bool>) -> Result<Self> {
        if include.is_some() && (include != Some(true) || !self.paid_expiry) {
            return Err(invalid());
        }
        self.signed_ends = include.is_some();
        Ok(self)
    }

    pub(super) fn retiring(&self) -> bool {
        self.retirement.is_some() || self.expired_roster
    }

    pub(super) fn remove_inactive(review: &str, count: usize) -> Result<Self> {
        let mut prior = Self::confirmed(review, Some(count))?;
        prior.retirement = Some(Retirement::Inactive);
        Ok(prior)
    }

    pub(super) fn remove_lapsed(review: &str, count: usize) -> Result<Self> {
        let mut prior = Self::confirmed(review, Some(count))?;
        prior.retirement = Some(Retirement::Lapsed);
        Ok(prior)
    }

    pub(super) fn retirement(&self) -> Option<Retirement> {
        self.retirement
    }

    pub(super) fn exits(&self) -> Option<&Vec<String>> {
        self.exits.as_ref()
    }

    pub(super) fn leaving(&self, alias: &str) -> bool {
        self.exits
            .as_ref()
            .is_some_and(|entries| entries.iter().any(|item| item == alias))
    }

    pub(super) fn publish_selection(&self, view: &mut Value) {
        if let Some(entries) = self.exits() {
            view["exitingAccounts"] = json!(entries);
            if let Some(voluntary) = self.voluntary() {
                view["voluntaryPayers"] = json!(voluntary);
            }
            if self.retiring() {
                view["combinedExit"] = json!(true);
            }
        }
    }

    pub(super) fn accepts(&self, count: usize) -> bool {
        if self.retiring() {
            let leaving = self.exits().map_or(0, Vec::len);
            count > leaving && count < self.count && (!self.expired_roster || count >= 2)
        } else {
            self.count == count
        }
    }

    pub(super) fn read(
        &self,
        s: &OrchestrationStore,
        scope: &str,
        reset: i64,
        now: i64,
    ) -> Result<OriginalFunding> {
        if self.paid_expiry || self.retirement == Some(Retirement::Lapsed) {
            return OriginalFunding::load_lapsed(s, scope, reset, &self.review, self.count, now);
        }
        OriginalFunding::load(s, scope, reset, &self.review, self.count, now)
    }

    // The original ledger remains private. Show only a signed-in
    // participant's own earlier payments and the exact number of turns.
    pub(super) fn disclose(
        &self,
        s: &OrchestrationStore,
        run_id: &str,
        reset: i64,
        funds: &Funding,
        accounts: &[Value],
        now: i64,
        view: &mut Value,
    ) -> Result<()> {
        if !self.accepts(accounts.len()) {
            return Err(changed());
        }
        if let Some(exits) = self.exits() {
            let matched: Vec<_> = accounts
                .iter()
                .filter_map(|row| row["accountAlias"].as_str())
                .filter(|alias| self.leaving(alias))
                .collect();
            if matched.iter().copied().ne(exits.iter().map(String::as_str)) {
                return Err(changed());
            }
            self.publish_selection(view);
        }
        let source = self.read(s, &format!("run:{run_id}"), reset, now)?;
        let mut expired = Vec::new();
        let mut exhausted = Vec::new();
        let mut can_continue = false;
        let mut ended = Vec::new();
        let mut history = Vec::new();
        let mut scopes = Vec::new();
        let mut paying = Vec::new();
        let mut combined = 0usize;
        for row in accounts {
            if row["state"] != "current"
                && !(self.signed_ends && row["state"] == "ended" && row["current"] == false)
            {
                return Err(changed());
            }
            let alias = row["accountAlias"].as_str().ok_or_else(changed)?;
            let (member, limit, end, scope) = limits::current_member(
                s,
                run_id,
                reset,
                funds.get(alias)?,
                row,
                now,
                Some(&source),
                self.paid_expiry,
                self.signed_ends,
            )?;
            let spent = member.closing_balance()? == 0;
            if spent {
                if self.group().is_none()
                    || member.paid_summary().is_none()
                    || (self.exits.is_some() && !self.leaving(alias))
                {
                    return Err(changed());
                }
                exhausted.push(json!({"accountAlias":alias,"limitNano":limit,"resetAtMs":end}));
            } else if end > now && !self.leaving(alias) {
                can_continue = true;
            }
            if row["state"] == "ended" {
                if end > now {
                    return Err(changed());
                }
                ended.push(alias.to_owned());
            }
            if self.paid_expiry {
                if end <= now {
                    expired.push(json!({"accountAlias":alias,"resetAtMs":end}));
                }
                if self.exits.is_some() && self.forced(alias) != (end <= now || spent) {
                    return Err(changed());
                }
            }
            combined = combined
                .checked_add(member.billed_turns()?)
                .filter(|count| *count <= 1024)
                .ok_or_else(changed)?;
            let prior = member.prior_summary()?.map(|(settled, turns, periods)|
                json!({"settledNano":settled,"turns":turns,"periods":periods}));
            if self.retiring() {
                scopes.push(scope);
                paying.push(member);
            }
            if self.group().is_some() {
                history.push(json!({"accountAlias":alias, "earlier":prior}));
            } else if let Some(earlier) = prior {
                view["priorUsage"] = earlier;
            }
        }
        if !can_continue {
            return Err(changed());
        }
        if !exhausted.is_empty() {
            view["exhaustedPayers"] = json!(exhausted);
        }
        if self.paid_expiry {
            if expired.is_empty()
                || expired.len() >= accounts.len()
                || self.retiring() != self.expired_roster
            {
                return Err(changed());
            }
            view["expiredPayers"] = json!(expired);
            if self.signed_ends {
                if ended.is_empty() || ended.len() >= accounts.len() {
                    return Err(changed());
                }
                view["endedPayers"] = json!(ended);
            }
        }
        let retirement = if self.expired_roster {
            view["expiredRoster"] = json!(true);
            let kind = source.absent_class(&paying, now)?;
            if self.retirement.is_some_and(|p| p != kind) {
                return Err(changed());
            }
            Some(kind)
        } else {
            self.retirement
        };
        if let Some(kind) = retirement {
            let unused = source.retiring(s, &scopes, &paying, kind, now, self.expired_roster)?;
            if unused.iter().any(|entry| {
                accounts
                    .iter()
                    .any(|row| row["accountAlias"] == entry.account_alias)
            }) {
                return Err(changed());
            }
            view[account_field(kind)] = json!(unused);
        }
        if self.group().is_some() {
            view["payerHistory"] = json!(history);
        }
        view["previousFunding"] = json!(self.review);
        Ok(())
    }
}
