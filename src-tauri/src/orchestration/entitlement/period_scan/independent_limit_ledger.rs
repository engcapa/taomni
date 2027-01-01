//! Add a future restriction only. No old settlement is reparented and no
//! existing policy can be replaced by this operation. The only removable
//! record is this owner's still unused, untouched original policy.
use super::{
    Change, Identity, OrchestrationStore, Participant, Result, canonical_limit, changed,
    fingerprint, invalid,
};
use crate::orchestration::{
    billing_admission, billing_receipts::entitlement::boundary::period_scan::account, budget_scope,
    budget_store::build_budget_scope_key, scheduler::store_msg_err,
};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

const POLICY: &str = "budget.direct.limit.v1";

#[derive(Serialize, PartialEq, Eq)]
pub(super) struct Entry {
    pub run: String,
    pub amount: String,
    pub reset: i64,
    identity: Identity,
    scope: String,
    receipt: Option<Receipt>,
}

#[derive(Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Receipt {
    operation: String,
    at: i64,
    // Opaque binding. Never copy the original account, login, policy key
    // or any part of a signed billing report into the event or audit.
    binding: String,
}

fn exact_scope(identity: &Identity, run: &str, reset: i64) -> Result<String> {
    let scope = build_budget_scope_key(
        &identity.account,
        &identity.provider,
        "local",
        run,
        Some(reset),
    );
    let (name, provider, period) = account::selection(&scope, run)?;
    if name != identity.account || provider != identity.provider || period != reset {
        return Err(invalid());
    }
    Ok(scope)
}

fn matching(s: &OrchestrationStore, run: &str, identity: &Identity) -> Result<Vec<String>> {
    let agent = match identity.provider.as_str() {
        "codex" => "Codex",
        "claude-code" => "Claude Code",
        "google-gemini" => "ACP · Gemini",
        "deepseek" => "DeepSeek API",
        _ => return Err(invalid()),
    };
    Ok(s.matching_budget_scopes(Some(run), agent, "local", None)?
        .into_iter()
        .filter(|scope| {
            budget_scope::requires_account_attestation(scope)
                && billing_admission::applies(scope, &identity.account)
        })
        .collect())
}

fn isolated(s: &OrchestrationStore, scope: &str, run: &str, rows: u32) -> Result<()> {
    use crate::orchestration::budget_actor_recovery::FENCED_EXIT;
    let ok:bool=s.conn.query_row(
        &format!("SELECT (SELECT COUNT(*) FROM budget_reservations WHERE scope_key=?1)=?2
            AND NOT EXISTS(SELECT 1 FROM budget_cycle_rollovers WHERE scope_key=?1)
            AND NOT EXISTS(SELECT 1 FROM budget_blocks WHERE scope_key=?1)
            AND NOT EXISTS(SELECT 1 FROM tasks t JOIN dispatches d ON d.task_id=t.id
                    WHERE t.run_id=?3 AND (d.slot_held!=0 OR (d.state!='settled' AND NOT (
                        d.state='fenced' AND EXISTS(SELECT 1 FROM fenced_dispatch_exits f WHERE {FENCED_EXIT})))))
            AND NOT EXISTS(SELECT 1 FROM resume_queue q WHERE q.run_id=?3)"),
        params![scope,rows,run],|r|r.get(0)
    ).map_err(|_|changed())?;
    if !ok {
        return Err(changed());
    }
    Ok(())
}

impl Entry {
    pub(super) fn original_times(
        s: &OrchestrationStore,
        identity: &Identity,
        run: &str,
    ) -> Result<(i64, i64)> {
        let available = matching(s, run, identity)?;
        let [scope] = available.as_slice() else {
            return Err(changed());
        };
        s.conn
            .query_row(
                "SELECT updated_at_ms,reset_at_ms FROM budget_reservations WHERE scope_key=?1
            AND state='policy' AND dispatch_id='__policy__' AND turn_id='__policy__'",
                [scope],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|_| changed())
    }

    pub(super) fn original_operation(&self) -> Result<&str> {
        self.receipt
            .as_ref()
            .map(|r| r.operation.as_str())
            .ok_or_else(changed)
    }

    pub(super) fn vacancy(&self, s: &OrchestrationStore, reset: i64) -> Result<()> {
        let scope = exact_scope(&self.identity, &self.run, reset)?;
        if scope == self.scope || self.receipt.is_none() {
            return Err(changed());
        }
        isolated(s, &scope, &self.run, 0)?;
        let exists: bool = s
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM settings WHERE key=?1)",
                [budget_scope::personal_limit(&scope)],
                |r| r.get(0),
            )
            .map_err(|_| changed())?;
        if exists { Err(changed()) } else { Ok(()) }
    }

    pub(super) fn retired(&self, s: &OrchestrationStore) -> Result<bool> {
        isolated(s, &self.scope, &self.run, 0)?;
        s.conn
            .query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM settings WHERE key=?1)",
                [budget_scope::personal_limit(&self.scope)],
                |r| r.get(0),
            )
            .map_err(|_| changed())
    }

    pub(super) fn successor(
        &self,
        s: &OrchestrationStore,
        who: &Participant,
        change: &Change,
        now: i64,
    ) -> Result<Self> {
        if who.end_ms <= now || self.receipt.is_none() {
            return Err(changed());
        }
        Self::inspect(s, &self.run, self.identity.clone(), who, change, now)
    }

    pub(super) fn issued_at(&self) -> Option<i64> {
        self.receipt.as_ref().map(|receipt| receipt.at)
    }

    pub(super) fn inspect(
        s: &OrchestrationStore,
        run: &str,
        identity: Identity,
        who: &Participant,
        change: &Change,
        now: i64,
    ) -> Result<Self> {
        // Only the verified history resolver can supply an earlier period
        // for the withdrawal leg. All public requests select a live period.
        if (who.end_ms <= now && !matches!(change, Change::Withdraw {}))
            || identity.account_alias(s.generation()) != who.account_alias
            || identity.provider != who.provider
        {
            return Err(changed());
        }
        let available = matching(s, run, &identity)?;
        match change {
            Change::Replace { .. } => Err(invalid()),
            Change::Set {
                limit_nano,
                reset_at_ms,
            } => {
                canonical_limit(limit_nano)?;
                if !available.is_empty() || *reset_at_ms <= now || *reset_at_ms > who.end_ms {
                    return Err(changed());
                }
                let scope = exact_scope(&identity, run, *reset_at_ms)?;
                isolated(s, &scope, run, 0)?;
                let present: bool = s
                    .conn
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM settings WHERE key=?1)",
                        [budget_scope::personal_limit(&scope)],
                        |r| r.get(0),
                    )
                    .map_err(|_| changed())?;
                if present {
                    return Err(changed());
                }
                Ok(Self {
                    run: run.into(),
                    scope,
                    identity,
                    amount: limit_nano.clone(),
                    reset: *reset_at_ms,
                    receipt: None,
                })
            }
            Change::Withdraw {} => {
                let [scope] = available.as_slice() else {
                    return Err(changed());
                };
                isolated(s, scope, run, 1)?;
                Self::original(s, run, identity, who, scope, now, false)
            }
        }
    }

    /// A used policy is available only for a new funding review. It can
    /// never pass the one-row isolation required for withdrawal.
    pub(super) fn settled(
        s: &OrchestrationStore,
        run: &str,
        identity: &Identity,
        who: &Participant,
        now: i64,
        turns: usize,
        closed_at: Option<i64>,
    ) -> Result<Self> {
        let valid_period = match closed_at {
            None => who.end_ms > now,
            Some(closing) => closing > 0 && (closing..=now).contains(&who.end_ms),
        };
        if !(1..=1024).contains(&turns)
            || !valid_period
            || identity.account_alias(s.generation()) != who.account_alias
            || identity.provider != who.provider
        {
            return Err(changed());
        }
        let available = matching(s, run, identity)?;
        let [scope] = available.as_slice() else {
            return Err(changed());
        };
        isolated(s, scope, run, 1 + turns as u32)?;
        Self::original(s, run, identity.clone(), who, scope, now, true)
    }

    pub(super) fn scope(&self) -> &str {
        &self.scope
    }

    fn original(
        s: &OrchestrationStore,
        run: &str,
        identity: Identity,
        who: &Participant,
        scope: &str,
        now: i64,
        used: bool,
    ) -> Result<Self> {
        let (amount,reset,raw,at):(String,i64,String,i64)=s.conn.query_row(
                    "SELECT b.limit_nano,b.reset_at_ms,a.value_json,a.updated_at
                     FROM budget_reservations b JOIN settings a ON a.key=?2 AND (a.updated_at=b.updated_at_ms OR
                           (?3 AND b.warned_80=1 AND b.updated_at_ms BETWEEN a.updated_at AND ?4))
                     WHERE b.scope_key=?1 AND b.state='policy' AND b.dispatch_id='__policy__'
                      AND b.turn_id='__policy__' AND (b.warned_80=0 OR (?3 AND b.warned_80=1)) AND b.reserved_nano='0' AND b.settled_nano='0'",
                    params![scope,budget_scope::personal_limit(scope),used,now],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))
                ).map_err(|_|changed())?;
        canonical_limit(&amount)?;
        let receipt: Receipt = serde_json::from_str(&raw).map_err(|_| changed())?;
        let op = Uuid::parse_str(&receipt.operation).map_err(|_| changed())?;
        if op.to_string() != receipt.operation
            || op.get_version_num() != 4
            || receipt.at != at
            || json!(receipt).to_string() != raw
            || at <= 0
            || now < at
            || reset <= at
            || reset > who.end_ms
            || exact_scope(&identity, run, reset)? != scope
        {
            return Err(changed());
        }
        let mut entry = Self {
            run: run.into(),
            scope: scope.to_owned(),
            identity,
            amount,
            reset,
            receipt: None,
        };
        if entry.binding(s, who, &receipt.operation, at) != receipt.binding {
            return Err(changed());
        }
        let ok: bool = s
            .conn
            .query_row(
                "SELECT COUNT(*)=1 AND SUM(CASE WHEN actor='desktop:main' AND policy=?2
                      AND decision='set' AND result=?3 AND created_at=?4 THEN 1 ELSE 0 END)=1
                     FROM audit_log WHERE operation_id=?1",
                params![receipt.operation, POLICY, raw, at],
                |r| r.get(0),
            )
            .map_err(|_| changed())?;
        if !ok {
            return Err(changed());
        }
        entry.receipt = Some(receipt);
        Ok(entry)
    }

    fn binding(
        &self,
        s: &OrchestrationStore,
        who: &Participant,
        operation: &str,
        now: i64,
    ) -> String {
        hex::encode(fingerprint(&json!([
            POLICY,
            s.generation(),
            self.run,
            self.scope,
            self.identity,
            who.account_alias,
            who.issuer_alias,
            who.plan_id,
            who.end_ms,
            self.reset,
            self.amount,
            operation,
            now
        ])))
    }

    pub(super) fn apply(
        &self,
        s: &mut OrchestrationStore,
        who: &Participant,
        change: &Change,
        now: i64,
    ) -> Result<String> {
        if s.conn.is_autocommit()
            || Self::inspect(s, &self.run, self.identity.clone(), who, change, now)? != *self
        {
            return Err(changed());
        }
        let operation = Uuid::new_v4().to_string();
        let key = budget_scope::personal_limit(&self.scope);
        let info = Receipt {
            operation: operation.clone(),
            at: now,
            binding: self.binding(s, who, &operation, now),
        };
        let (decision, output) = match &self.receipt {
            None => {
                s.set_budget_policy(
                    &self.scope,
                    canonical_limit(&self.amount)?,
                    Some(self.reset),
                    now,
                )?;
                let raw = json!(info);
                if s.conn
                    .execute(
                        "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)",
                        params![key, raw.to_string(), now],
                    )
                    .map_err(|_| changed())?
                    != 1
                {
                    return Err(changed());
                }
                ("set", raw)
            }
            Some(original) => {
                if s.conn.execute(
                  "DELETE FROM budget_reservations WHERE scope_key=?1 AND state='policy'
                   AND dispatch_id='__policy__' AND turn_id='__policy__' AND limit_nano=?2 AND reset_at_ms=?3
                   AND updated_at_ms=?4 AND reserved_nano='0' AND settled_nano='0' AND warned_80=0",
                   params![self.scope,self.amount,self.reset,original.at]
                ).map_err(|_|changed())?!=1 || s.conn.execute(
                    "DELETE FROM settings WHERE key=?1 AND value_json=?2 AND updated_at=?3",
                    params![key,json!(original).to_string(),original.at]
                ).map_err(|_|changed())?!=1{return Err(changed());}
                (
                    "withdraw",
                    json!({"change":info,"reverses":original.operation}),
                )
            }
        };
        if s.conn
            .execute(
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
             VALUES(?1,'desktop:main',?2,?3,?4,?5)",
                params![operation, POLICY, decision, output.to_string(), now],
            )
            .map_err(|_| changed())?
            != 1
        {
            return Err(changed());
        }
        s.append_event(
            Some(&self.run),
            &operation,
            1,
            "budget.independent_limit",
            &json!({"operationId":operation,"action":decision}),
            now,
        )
        .map_err(|e| store_msg_err(&e))?;
        if self.receipt.is_none() {
            let saved = Self::inspect(
                s,
                &self.run,
                self.identity.clone(),
                who,
                &Change::Withdraw {},
                now,
            )?;
            if saved.scope != self.scope
                || saved.receipt.as_ref().map(|v| &v.operation) != Some(&operation)
            {
                return Err(changed());
            }
        } else {
            isolated(s, &self.scope, &self.run, 0)?;
            if !matching(s, &self.run, &self.identity)?.is_empty() {
                return Err(changed());
            }
        }
        Ok(operation)
    }
}
