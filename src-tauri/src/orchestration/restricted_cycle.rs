//! One explicitly approved run cycle. Every reservation must already have
//! reserved the same turn against an admitted account in this transaction.
//! A backup retains this restriction but cannot confer the local authority.
use super::{OrchestrationError, OrchestrationStore};
use crate::orchestration::{
    billing_admission,
    billing_identity::{self, Identity},
    budget_scope,
    budget_store::build_budget_scope_key,
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use uuid::Uuid;

#[path = "restricted_opening.rs"]
mod opening;
#[path = "restricted_other_account.rs"]
mod other_account;
pub(in crate::orchestration) use other_account::other_payer;
#[path = "restricted_predecessor.rs"]
mod predecessor;
pub(in crate::orchestration) use predecessor::{OriginalFunding, Retirement, Unused};

// Bound the backwards walk and its per-member consent history together.
// This does not extend any other type of personal renewal authorization.
pub(in crate::orchestration) const MAX_REVIEW_PERIODS: usize = 12;

/// A replacement always names the departing payer. Only an explicit
/// interval can reach back past the last close, and its history is exact.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::orchestration) enum ReplacementHistory {
    LastClose,
    SingleExit(usize),
    JointExit(usize),
}

/// Reading a series of reductions and reading an interval with unchanged
/// membership are separate choices. Neither may extend an immediate review.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::orchestration) enum Readmission {
    Single(Retirement),
    Group,
    Series(usize),
    Window(usize),
    // Exactly one departure at the oldest close, no other changes.
    SingleGap(usize),
    // One original reduction, followed by partial returns of every
    // departing member except the final candidate under review.
    Remaining(usize),
    // At least two different departure approvals, followed by partial
    // returns. Only one of the original payers is still absent.
    Staggered(usize),
    // An immediate replacement and one after an explicit interval both
    // bind the named exit. Neither can reuse an ordinary readmission.
    Replacement {
        kind: Retirement,
        history: ReplacementHistory,
        leaving: [u8; 16],
    },
    Rejoined(usize),
    Repeated(usize),
    // At least one previous return must belong to someone still absent.
    // A distinct request and receipt may include a single missing person.
    Absent(usize),
}

impl Readmission {
    pub(in crate::orchestration) fn grouped(self) -> bool {
        matches!(
            self,
            Self::Group
                | Self::Series(_)
                | Self::Window(_)
                | Self::SingleGap(_)
                | Self::Remaining(_)
                | Self::Staggered(_)
                | Self::Rejoined(_)
                | Self::Repeated(_)
                | Self::Absent(_)
        )
    }
}

pub(in crate::orchestration) type Returning = (Unused, Member, String);

type Result<T> = std::result::Result<T, OrchestrationError>;
fn reset_required() -> OrchestrationError {
    OrchestrationError::new(
        crate::orchestration::contract::ErrorCode::ScopeDenied,
        false,
        "orch.error.budgetFundingRestricted",
    )
}

const POLICY: &str = "budget.restricted.renewal.v1";

fn hash(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration) struct Member {
    key: String,
    witness: String,
    scope: String,
    receipt: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "opening::present"
    )]
    opening: Option<opening::Opening>,
    limit: String,
    end: i64,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration) struct Funding {
    operation: String,
    profile: String,
    authorities: String,
    review: String,
    scope: String,
    previous: i64,
    next: i64,
    amount: String,
    members: Vec<Member>,
}

fn witness(s: &OrchestrationStore, key: &str) -> Result<String> {
    s.conn
        .query_row(
            "SELECT value_json FROM settings WHERE key=?1",
            [format!("provider.witness.v1.{key}")],
            |r| r.get::<_, String>(0),
        )
        .map(|raw| hash(&raw))
        .map_err(|_| reset_required())
}

impl Member {
    pub(in crate::orchestration) fn bind(
        s: &OrchestrationStore,
        identity: &Identity,
        run: &str,
        end: i64,
        limit: &str,
        original: &str,
    ) -> Result<Self> {
        let scope = build_budget_scope_key(
            &identity.account,
            &identity.provider,
            "local",
            run,
            Some(end),
        );
        let key = billing_admission::proof_key(identity)?;
        let receipt: String = s
            .conn
            .query_row(
                "SELECT p.value_json FROM settings p JOIN audit_log a ON a.result=p.value_json
             AND a.created_at=p.updated_at AND a.policy='budget.direct.limit.v1'
             AND a.decision='set' AND a.actor='desktop:main'
             WHERE p.key=?1 AND a.operation_id=?2",
                params![budget_scope::personal_limit(&scope), original],
                |r| r.get(0),
            )
            .map_err(|_| reset_required())?;
        Ok(Self {
            witness: witness(s, &key)?,
            key,
            scope: hash(&scope),
            receipt: hash(&receipt),
            opening: None,
            limit: limit.to_owned(),
            end,
        })
    }

    // Policy timestamps can advance on the first 80% warning. Compare
    // the durable creation record, amount and boundary, not that timestamp.
    fn same(&self, s: &OrchestrationStore, scope: &str) -> Result<()> {
        let key = budget_scope::personal_limit(scope);
        let raw:String=s.conn.query_row(
            "SELECT a.value_json FROM budget_reservations b JOIN settings a ON a.key=?2
             WHERE b.scope_key=?1 AND b.dispatch_id='__policy__' AND b.turn_id='__policy__'
               AND b.state='policy' AND b.limit_nano=?3 AND b.reset_at_ms=?4
               AND (SELECT COUNT(*) FROM audit_log WHERE operation_id=json_extract(a.value_json,'$.operation'))=1
               AND EXISTS (SELECT 1 FROM audit_log u WHERE u.operation_id=json_extract(a.value_json,'$.operation')
                 AND u.decision='set' AND u.policy='budget.direct.limit.v1' AND u.actor='desktop:main'
                 AND u.created_at=a.updated_at AND u.result=a.value_json)",
            params![scope,key,self.limit,self.end],|r|r.get(0),
        ).map_err(|_|reset_required())?;
        if self.scope != hash(scope)
            || self.receipt != hash(&raw)
            || self.witness != witness(s, &self.key)?
        {
            return Err(reset_required());
        }
        Ok(())
    }
}

impl Funding {
    pub(in crate::orchestration) fn new(
        s: &OrchestrationStore,
        review: String,
        scope: &str,
        previous: i64,
        next: i64,
        amount: String,
        members: Vec<Member>,
    ) -> Self {
        Self {
            operation: Uuid::new_v4().to_string(),
            profile: hash(s.generation()),
            authorities: hex::encode(billing_identity::authority_version()),
            review,
            scope: hash(scope),
            previous,
            next,
            amount,
            members,
        }
    }

    pub(super) fn validate(
        &self,
        s: &OrchestrationStore,
        scope: &str,
        previous: i64,
        next: i64,
        amount: u128,
        now: i64,
        carry: Option<&str>,
    ) -> Result<String> {
        let mut keys = BTreeSet::new();
        let mut scopes = BTreeSet::new();
        let mut total = 0u128;
        if carry.is_some()
            || !scope.starts_with("run:")
            || scope == "run:*"
            || self.scope != hash(scope)
            || self.previous != previous
            || self.next != next
            || now >= next
            || self.profile != hash(s.generation())
            || self.authorities != hex::encode(billing_identity::authority_version())
            || self.amount != amount.to_string()
            || self.review.len() != 64
            || !(1..=7).contains(&self.members.len())
        {
            return Err(reset_required());
        }
        let mut turns = 0usize;
        for member in &self.members {
            member.check_paid_close(previous)?;
            turns = turns
                .checked_add(member.billed_turns()?)
                .filter(|count| *count <= 1024)
                .ok_or_else(reset_required)?;
            if member.end < next || !keys.insert(&member.key) || !scopes.insert(&member.scope) {
                return Err(reset_required());
            }
            total = total
                .checked_add(member.capacity()?)
                .ok_or_else(reset_required)?;
        }
        if total < amount || amount == 0 {
            return Err(reset_required());
        }
        Ok(json!(self).to_string())
    }

    fn audit(&self) -> String {
        json!({"operation":self.operation,"funding":hash(&json!(self).to_string())}).to_string()
    }

    fn verify(&self, s: &OrchestrationStore, at: i64) -> Result<()> {
        let valid:bool=s.conn.query_row(
            "SELECT count(*)=1 AND count(CASE WHEN actor='desktop:main' AND policy=?2 AND decision='confirmed'
             AND result=?3 AND created_at=?4 THEN 1 END)=1 FROM audit_log WHERE operation_id=?1",
            params![self.operation,POLICY,self.audit(),at],|r|r.get(0),
        ).map_err(|_|reset_required())?;
        if !valid {
            return Err(reset_required());
        }
        Ok(())
    }

    pub(in crate::orchestration) fn record(
        &self,
        s: &OrchestrationStore,
        scope: &str,
        at: i64,
    ) -> Result<String> {
        if s.conn.is_autocommit()
            || s.conn
                .execute(
                    "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
             VALUES(?1,'desktop:main',?2,'confirmed',?3,?4)",
                    params![self.operation, POLICY, self.audit(), at],
                )
                .map_err(|_| reset_required())?
                != 1
        {
            return Err(reset_required());
        }
        self.verify(s, at)?;
        let saved = latest(s, scope)?.ok_or_else(reset_required)?;
        if saved.raw != json!(self).to_string() || saved.at != at || saved.next != self.next {
            return Err(reset_required());
        }
        Ok(self.operation.clone())
    }
}

struct Closed {
    raw: String,
    previous: i64,
    next: i64,
    at: i64,
}

fn latest(s: &OrchestrationStore, scope: &str) -> Result<Option<Closed>> {
    if !scope.starts_with("run:") {
        return Ok(None);
    }
    let row = s
        .conn
        .query_row(
            "SELECT restricted_funding_json,previous_reset_at_ms,next_reset_at_ms,renewed_at_ms
         FROM budget_cycle_rollovers WHERE scope_key=?1 ORDER BY previous_reset_at_ms DESC LIMIT 1",
            [scope],
            |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                ))
            },
        )
        .optional()
        .map_err(|_| reset_required())?;
    Ok(row.and_then(|(value, previous, next, at)| {
        value.map(|raw| Closed {
            raw,
            previous,
            next,
            at,
        })
    }))
}

pub(super) fn protect(s: &OrchestrationStore, scope: &str, now: i64) -> Result<()> {
    let run = if scope.starts_with("acct:") {
        scope
            .split('|')
            .find(|p| p.starts_with("run:"))
            .unwrap_or("")
    } else {
        scope
    };
    let Some(closed) = latest(s, run)? else {
        return Ok(());
    };
    if closed.next <= s.authorization_now(now) {
        return Ok(());
    }
    let funding: Funding = serde_json::from_str(&closed.raw).map_err(|_| reset_required())?;
    if scope == run || funding.members.iter().any(|m| m.scope == hash(scope)) {
        return Err(reset_required());
    }
    Ok(())
}

// A restricted run cannot finance a derived run, unattended occurrence,
// detached environment, unmanaged launch or delegation reservation.
pub(in crate::orchestration) fn check_source(
    s: &OrchestrationStore,
    task: &str,
    dispatch: &str,
    scopes: &[String],
    origins: &[String],
    automation: &[String],
    explicit: Option<&str>,
    managed: bool,
    now: i64,
) -> Result<()> {
    let run: String = s
        .conn
        .query_row("SELECT run_id FROM tasks WHERE id=?1", [task], |r| r.get(0))
        .map_err(|_| reset_required())?;
    let actual = format!("run:{run}");
    let mut checks = BTreeSet::from([actual.as_str()]);
    checks.extend(
        scopes
            .iter()
            .filter_map(|s| {
                if s.starts_with("acct:") {
                    s.split('|').find(|p| p.starts_with("run:"))
                } else if s.starts_with("run:") {
                    Some(s.as_str())
                } else {
                    None
                }
            })
            .filter(|v| *v != "run:*"),
    );
    for scope in checks {
        let Some(closed) = latest(s, scope)? else {
            continue;
        };
        if scope != actual
            || !managed
            || !origins.is_empty()
            || !automation.is_empty()
            || explicit.is_some_and(|key| key != scope)
            || !scopes.contains(&actual)
            || s.dispatch_budget_environment(task, dispatch)? != "local"
            || closed.next <= s.authorization_now(now)
        {
            return Err(reset_required());
        }
    }
    Ok(())
}

pub(in crate::orchestration) fn reservation(
    s: &OrchestrationStore,
    scope: &str,
    dispatch: &str,
    turn: &str,
    amount: u128,
    now: i64,
) -> Result<()> {
    let Some(closed) = latest(s, scope)? else {
        return Ok(());
    };
    let (identity, live) =
        billing_admission::reserved_login(dispatch).ok_or_else(reset_required)?;
    closed.admit(s, scope, &identity, &live, dispatch, turn, amount, now)
}

impl Closed {
    fn admit(
        &self,
        s: &OrchestrationStore,
        scope: &str,
        identity: &Identity,
        live: &str,
        dispatch: &str,
        turn: &str,
        amount: u128,
        now: i64,
    ) -> Result<()> {
        let run = scope.strip_prefix("run:").ok_or_else(reset_required)?;
        let funding: Funding = serde_json::from_str(&self.raw).map_err(|_| reset_required())?;
        let now = s.authorization_now(now);
        if self.at > now || self.at < self.previous || self.next <= now {
            return Err(reset_required());
        }
        let limit:String=s.conn.query_row(
            "SELECT limit_nano FROM budget_reservations WHERE scope_key=?1
              AND dispatch_id='__policy__' AND turn_id='__policy__' AND state='policy' AND reset_at_ms=?2",
            params![scope,self.next],|r|r.get(0),
        ).map_err(|_|reset_required())?;
        if funding.validate(
            s,
            scope,
            self.previous,
            self.next,
            limit.parse().map_err(|_| reset_required())?,
            now,
            None,
        )? != self.raw
        {
            return Err(reset_required());
        }
        funding.verify(s, self.at)?;
        let key = billing_admission::proof_key(identity)?;
        let entry = funding
            .members
            .iter()
            .find(|item| item.key == key)
            .ok_or_else(reset_required)?;
        if entry.witness != hash(&json!(live).to_string()) {
            return Err(reset_required());
        }
        let selected = build_budget_scope_key(
            &identity.account,
            &identity.provider,
            "local",
            run,
            Some(entry.end),
        );
        entry.same(s, &selected)?;
        entry.recheck_opening(s, &selected, scope, self.previous, false)?;
        // Account keys sort before run keys. A failure here rolls back
        // every earlier reservation, including its warning event.
        let paired: bool = s
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM budget_reservations
             WHERE scope_key=?1 AND dispatch_id=?2 AND turn_id=?3 AND state='reserved'
                AND reset_at_ms=?4 AND limit_nano=?5 AND reserved_nano=?6)",
                params![
                    selected,
                    dispatch,
                    turn,
                    entry.end,
                    entry.limit,
                    amount.to_string()
                ],
                |r| r.get(0),
            )
            .map_err(|_| reset_required())?;
        if !paired {
            return Err(reset_required());
        }
        Ok(())
    }
}

pub(in crate::orchestration) fn status(
    s: &OrchestrationStore,
    scope: &str,
    reset: Option<i64>,
) -> Result<Option<serde_json::Value>> {
    if !scope.starts_with("run:") || reset.is_none() {
        return Ok(None);
    }
    // A read-only secondary instance may be attached to an older writer.
    let version = s
        .conn
        .pragma_query_value(None, "user_version", |r| r.get::<_, i32>(0))
        .map_err(|_| reset_required())?;
    if version < 34 {
        return Ok(None);
    }
    let Some(closed) = latest(s, scope)? else {
        return Ok(None);
    };
    let funding: Funding = serde_json::from_str(&closed.raw).map_err(|_| reset_required())?;
    if Some(closed.next) != reset
        || funding.scope != hash(scope)
        || funding.next != closed.next
        || !(1..=7).contains(&funding.members.len())
    {
        return Err(reset_required());
    }
    Ok(Some(
        json!({"accounts":funding.members.len(),"resetAtMs":closed.next,"review":funding.review}),
    ))
}
