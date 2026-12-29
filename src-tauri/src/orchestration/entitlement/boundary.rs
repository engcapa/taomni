//! Optional budget boundary from two consecutive signed subscription reports.
//! Never infer a monetary limit, exchange rate or release decision.
use super::{Balance, OrchestrationStore, Result, changed, fingerprint, invalid, ledger, token};
use crate::orchestration::{
    contract::{ErrorCode, OrchestrationError},
    dispatch_cmd::DispatchHostContext,
    run_budget,
    service::OrchestrationService,
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[path = "scope_evidence.rs"]
mod scope_evidence;
use scope_evidence::Account;

struct Context<'a> {
    instance: &'a str,
    epoch: u64,
    run: &'a str,
    scope: &'a str,
    renewal: &'a str,
    now: i64,
    include_accounts: bool,
}

#[derive(Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Member {
    account_alias: String,
    plan_id: String,
    currency: String,
    previous_revision: String,
    revision: String,
    turns: usize,
}

struct Selection {
    accounts: Vec<Account>,
    digest: String,
}

impl Selection {
    fn primary(&self) -> Result<&Account> {
        self.accounts.first().ok_or_else(changed)
    }

    fn members(&self) -> Option<Vec<Member>> {
        (self.accounts.len() > 1).then(|| {
            self.accounts
                .iter()
                .map(|a| Member {
                    account_alias: a
                        .current
                        .identity
                        .account_alias(&a.current.profile_generation),
                    plan_id: a.current.plan_id.clone(),
                    currency: a.current.currency.clone(),
                    previous_revision: a.previous.revision.to_string(),
                    revision: a.current.revision.to_string(),
                    turns: a.turns,
                })
                .collect()
        })
    }

    fn view(&self) -> Result<Value> {
        let account = self.primary()?;
        let before = &account.previous;
        let next = &account.current;
        let mut value = json!({
            "provider":next.identity.provider,"previousStartMs":before.cycle_start_ms,
            "startMs":next.cycle_start_ms,"endMs":next.cycle_end_ms,
            "review":self.digest
        });
        if let Some(members) = self.members() {
            value["accounts"] = json!(members);
        } else {
            value["accountAlias"] = json!(next.identity.account_alias(&next.profile_generation));
            value["planId"] = json!(next.plan_id);
            value["previousRevision"] = json!(before.revision.to_string());
            value["revision"] = json!(next.revision.to_string());
        }
        Ok(value)
    }

    fn audit(&self, scope: &str, reset: i64, next: i64) -> Result<String> {
        let evidence = |a: &Account| {
            json!({
                "previous":a.previous.cycle(),"previousRevision":a.previous.revision.to_string(),
                "current":a.current.cycle(),"revision":a.current.revision.to_string()
            })
        };
        let mut audit = if self.accounts.len() == 1 {
            evidence(self.primary()?)
        } else {
            let records: Vec<_> = self
                .accounts
                .iter()
                .map(|a| {
                    let mut record = evidence(a);
                    record["turns"] = json!(a.turns);
                    record
                })
                .collect();
            json!({"accounts":records})
        };
        audit["scopeSha256"] = json!(hex::encode(Sha256::digest(scope.as_bytes())));
        audit["fromMs"] = json!(reset);
        audit["untilMs"] = json!(next);
        audit["review"] = json!(self.digest);
        Ok(audit.to_string())
    }
}

fn outdated() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::PreviewStale,
        false,
        "orch.error.budgetClosingChanged",
    )
}

fn account<'a>(scope: &'a str, run: &str) -> Result<(&'a str, &'a str)> {
    let parts: Vec<_> = scope.split('|').collect();
    let [acct, src, "env:local", target, reset] = parts.as_slice() else {
        return Err(invalid());
    };
    let account = acct
        .strip_prefix("acct:")
        .filter(|s| token(s))
        .ok_or_else(invalid)?;
    let provider = src
        .strip_prefix("src:")
        .filter(|s| matches!(*s, "claude-code" | "codex"))
        .ok_or_else(invalid)?;
    let run_id = target.strip_prefix("run:").ok_or_else(invalid)?;
    if !token(run) || !matches!(run_id, "*") && run_id != run || !reset.starts_with("reset:") {
        return Err(invalid());
    }
    Ok((account, provider))
}

// The offer is deliberately absent for an ambiguous account, provider,
// issuer or plan. No "latest account" fallback for an inherited policy.
fn pair(
    s: &OrchestrationStore,
    account: &str,
    provider: &str,
    reset: i64,
    now: i64,
) -> Result<Option<(Balance, Balance)>> {
    let mut q=s.conn.prepare(
        "SELECT a.cycle_ref,b.cycle_ref
         FROM billing_subscription_balances a
         JOIN billing_subscription_balances b ON a.series_ref=b.series_ref AND a.cycle_end_ms=b.cycle_start_ms
         WHERE a.profile_generation=?1 AND b.profile_generation=?1 AND b.cycle_start_ms=?2 AND b.cycle_end_ms>?3
           AND json_extract(json_extract(b.envelope,'$.payload'),'$.identity.account')=?4
           AND json_extract(json_extract(b.envelope,'$.payload'),'$.identity.provider')=?5
           AND NOT EXISTS(SELECT 1 FROM billing_subscription_balances n WHERE n.cycle_ref=a.cycle_ref AND n.revision>a.revision)
           AND NOT EXISTS(SELECT 1 FROM billing_subscription_balances n WHERE n.cycle_ref=b.cycle_ref AND n.revision>b.revision)
         LIMIT 2"
    ).map_err(|_|invalid())?;
    let rows = q
        .query_map(
            params![s.generation(), reset, now, account, provider],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .map_err(|_| invalid())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|_| invalid())?;
    let [(prior, current)] = rows.as_slice() else {
        return Ok(None);
    };
    let a = ledger::latest(s, prior)?.ok_or_else(changed)?.balance;
    let b = ledger::latest(s, current)?.ok_or_else(changed)?.balance;
    if a.series() != b.series()
        || b.identity.account != account
        || b.identity.provider != provider
        || a.cycle_end_ms != reset
        || b.cycle_start_ms != reset
        || b.cycle_end_ms <= now
        || a.issued_at_ms > now
        || b.issued_at_ms > now
        || a.currency != b.currency
    {
        return Err(changed());
    }
    Ok(Some((a, b)))
}

impl Context<'_> {
    fn select(&self, s: &OrchestrationStore) -> Result<Option<Selection>> {
        let selected = if self.scope.starts_with("acct:") {
            if self.include_accounts {
                return Err(invalid());
            }
            Some(account(self.scope, self.run)?)
        } else if self.scope == format!("run:{}", self.run)
            || self.scope == format!("trigger:cron-{}", self.run)
        {
            None
        } else {
            return Err(invalid());
        };
        let active:bool=s.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM runs WHERE id=?1 AND state='active' AND coordinator_principal='desktop-human')",
            [self.run],|r|r.get(0)).map_err(|_|invalid())?;
        if !active || self.instance.is_empty() || self.renewal.len() != 64 {
            return Err(invalid());
        }
        let budget = s.query_budget_status(self.scope)?;
        let reset = budget
            .reset_at_ms
            .filter(|v| *v > 0 && *v <= self.now)
            .ok_or_else(changed)?;
        if self.renewal != run_budget::renewal_review(s, &budget)? {
            return Err(changed());
        }
        let (accounts, attribution) = if let Some((account, provider)) = selected {
            let Some((previous, next)) = pair(s, account, provider, reset, self.now)? else {
                return Ok(None);
            };
            (
                vec![Account {
                    previous,
                    current: next,
                    turns: 0,
                }],
                None,
            )
        } else {
            let Some(evidence) = scope_evidence::signed(
                s,
                self.run,
                self.scope,
                reset,
                self.now,
                self.include_accounts,
            )?
            else {
                return Ok(None);
            };
            (evidence.accounts, Some(evidence.digest))
        };
        let first = accounts.first().ok_or_else(invalid)?;
        let previous = &first.previous;
        let next = &first.current;
        let start = s
            .conn
            .query_row(
                "SELECT previous_reset_at_ms FROM budget_cycle_rollovers
            WHERE scope_key=?1 AND next_reset_at_ms=?2",
                params![self.scope, reset],
                |r| r.get::<_, i64>(0),
            )
            .optional()
            .map_err(|_| invalid())?;
        if start.is_some_and(|v| v != previous.cycle_start_ms) {
            return Ok(None);
        }
        // A composite scope selects one exact account. Run and cron scopes
        // additionally verified each individual binding inside signed().
        if accounts.len() == 1 {
            // The same opaque account string can occur at different issuers.
            // Stop if even one current-period turn has no exact session binding.
            let mismatch:bool=s.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM budget_reservations r LEFT JOIN billing_identities i ON i.dispatch_id=r.dispatch_id
             WHERE r.scope_key=?1 AND r.dispatch_id!='__policy__' AND r.reset_at_ms=?2 AND (
               i.profile_generation IS NOT ?3 OR json_extract(i.identity_json,'$.account') IS NOT ?4
               OR json_extract(i.identity_json,'$.provider') IS NOT ?5
               OR json_extract(i.identity_json,'$.issuer') IS NOT ?6
               OR NOT EXISTS(SELECT 1 FROM sessions v WHERE v.dispatch_id=r.dispatch_id
                  AND v.provider=?5 AND v.native_session_ref=i.native_session_ref)))",
            params![self.scope,reset,s.generation(),next.identity.account,next.identity.provider,next.identity.issuer],|r|r.get(0)
        ).map_err(|_|invalid())?;
            if mismatch {
                return Ok(None);
            }
        }
        // Preserve the old receipt for one verified source. A multi-account
        // review commits to every authenticated pair and its coverage, never
        // just the first account or an aggregate turn count.
        let snapshot = if accounts.len() == 1 {
            json!([
                "taomni.subscription.boundary.v2",
                attribution,
                self.instance,
                self.epoch,
                s.generation(),
                self.run,
                self.scope,
                self.renewal,
                previous.view(),
                next.view()
            ])
        } else {
            let source = |r: &Balance| json!([r.view(), r.report_id, r.dispatch_id, r.identity]);
            let sources: Vec<_> = accounts
                .iter()
                .map(|a| json!([source(&a.previous), source(&a.current), a.turns]))
                .collect();
            json!([
                "taomni.subscription.boundary.v3",
                attribution,
                self.instance,
                self.epoch,
                s.generation(),
                self.run,
                self.scope,
                self.renewal,
                sources
            ])
        };
        Ok(Some(Selection {
            accounts,
            digest: hex::encode(fingerprint(&snapshot)),
        }))
    }
}

pub(super) fn offer(
    s: &OrchestrationStore,
    owner: &OrchestrationService,
    epoch: u64,
    now: i64,
    run: &str,
    scope: &str,
    renewal: &str,
    include_accounts: bool,
) -> Result<Value> {
    let context = Context {
        instance: owner.instance_id(),
        epoch,
        now,
        run,
        scope,
        renewal,
        include_accounts,
    };
    let boundary = context
        .select(s)?
        .map(|selection| selection.view())
        .transpose()?;
    Ok(
        json!({"status":"boundary","runId":run,"scopeKey":scope,"renewalReview":renewal,"boundary":boundary}),
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Decision {
    run_id: String,
    review: String,
    confirmed: bool,
    accounts: Option<Vec<Member>>,
}

pub(in crate::orchestration) struct Accepted {
    review: String,
    audit: String,
}

pub(in crate::orchestration) fn check(
    s: &OrchestrationStore,
    host: &DispatchHostContext,
    params: &Value,
    scope: &str,
    reset: i64,
    next: i64,
    now: i64,
) -> Result<Option<Accepted>> {
    let Some(raw) = params.get("subscriptionBoundary") else {
        return Ok(None);
    };
    if raw.get("accounts").is_some_and(|rows| {
        rows.as_array()
            .is_none_or(|a| !(2..=scope_evidence::MAX_ACCOUNTS).contains(&a.len()))
    }) {
        return Err(outdated());
    }
    let choice: Decision = serde_json::from_value(raw.clone()).map_err(|_| outdated())?;
    if !choice.confirmed
        || host.vault_locked
        || host.data_dir.is_none()
        || (scope.starts_with("acct:") && params["inheritComposite"] != true)
        || (!scope.starts_with("acct:") && params.get("inheritComposite").is_some())
        || s.conn.is_autocommit()
    {
        return Err(outdated());
    }
    let selection = Context {
        instance: &host.instance_id,
        epoch: host.vault_epoch,
        run: &choice.run_id,
        scope,
        renewal: params["renewalReview"].as_str().ok_or_else(outdated)?,
        now,
        include_accounts: choice.accounts.is_some(),
    }
    .select(s)
    .map_err(|_| outdated())?
    .ok_or_else(outdated)?;
    let current = &selection.primary().map_err(|_| outdated())?.current;
    if selection.digest != choice.review
        || selection.members() != choice.accounts
        || current.cycle_start_ms != reset
        || current.cycle_end_ms != next
    {
        return Err(outdated());
    }
    let audit = selection
        .audit(scope, reset, next)
        .map_err(|_| outdated())?;
    Ok(Some(Accepted {
        review: choice.review,
        audit,
    }))
}

impl Accepted {
    pub(in crate::orchestration) fn record(
        &self,
        s: &OrchestrationStore,
        id: &str,
        now: i64,
        receipt: &mut Value,
    ) -> Result<()> {
        s.conn
            .execute(
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
             VALUES(?1,'desktop:main','billing.subscription.boundary.v1','confirmed',?2,?3)",
                params![id, self.audit, now],
            )
            .map_err(|_| outdated())?;
        receipt["subscriptionBoundaryReview"] = json!(self.review);
        Ok(())
    }
}
