//! Resolve budget policy dimensions from Core-owned execution context.
//!
//! Enumerate conservative candidates first. Only an independently verified
//! managed login can narrow the resulting set at claim time. A task label
//! never determines a billed account.

use super::budget_store::{invalid_ledger, parse_nano};
use super::contract::OrchestrationError;
use super::scheduler::store_err;
use super::store::OrchestrationStore;
use super::usage_ledger::canonical_provider_instance;
use rusqlite::{OptionalExtension, params};

// An ordinary edit, even to the same value within the same millisecond,
// permanently retires the separate unused-policy withdrawal authority.
pub(super) fn personal_limit(scope: &str) -> String {
    use sha2::{Digest, Sha256};
    format!(
        "budget.direct.limit.v1.{}",
        hex::encode(Sha256::digest(scope.as_bytes()))
    )
}

pub(super) fn retire_personal_limit(
    store: &OrchestrationStore,
    scope: &str,
) -> Result<(), OrchestrationError> {
    if scope.starts_with("acct:") {
        store
            .conn
            .execute("DELETE FROM settings WHERE key=?1", [personal_limit(scope)])
            .map_err(|e| store_err("retire personal budget withdrawal", e))?;
    }
    Ok(())
}

pub(super) const LOCAL_ENV: &str = "local";

pub(super) fn requires_account_attestation(scope: &str) -> bool {
    scope.starts_with("account:") || scope.starts_with("acct:")
}

/// An unknown provider may match a provider policy; the actual launch adapter
/// has a separate mandatory admission check. Source aliases are canonicalized
/// consistently with the usage ledger.
fn source_matches(agent: &str, source: &str, gemini: bool) -> bool {
    if gemini {
        return source == "*" || canonical_provider_instance(source) == "google-gemini";
    }
    source == "*"
        || super::supervisor_actors::resolve_provider_model(agent, None)
            .map(|r| super::provider_label::policy_covers(r.provider_instance, source))
            .unwrap_or(true)
}

fn full_scope_matches(
    scope: &str,
    run: Option<&str>,
    agent: &str,
    environment: &str,
    gemini: bool,
) -> Result<bool, OrchestrationError> {
    let parts: Vec<_> = scope.split('|').collect();
    let [account, source, env, run_id, reset] = parts.as_slice() else {
        return Err(invalid_ledger());
    };
    let field = |v: &str| !v.is_empty();
    let _account = account
        .strip_prefix("acct:")
        .filter(|v| field(v))
        .ok_or_else(invalid_ledger)?;
    let source = source
        .strip_prefix("src:")
        .filter(|v| field(v))
        .ok_or_else(invalid_ledger)?;
    let env = env
        .strip_prefix("env:")
        .filter(|v| field(v))
        .ok_or_else(invalid_ledger)?;
    let scoped_run = run_id
        .strip_prefix("run:")
        .filter(|v| field(v))
        .ok_or_else(invalid_ledger)?;
    let reset = reset
        .strip_prefix("reset:")
        .filter(|v| field(v))
        .ok_or_else(invalid_ledger)?;
    if !matches!(reset, "none" | "*") && reset.parse::<i64>().is_err() {
        return Err(invalid_ledger());
    }
    Ok(source_matches(agent, source, gemini)
        && (env == "*" || env == environment)
        && (scoped_run == "*" || run == Some(scoped_run)))
}

pub(super) fn policy_reset(
    scope: &str,
    supplied: Option<i64>,
) -> Result<Option<i64>, OrchestrationError> {
    if !scope.starts_with("acct:") {
        return Ok(supplied);
    }
    // Validate the composite structure independently of the selector value.
    let _ = full_scope_matches(scope, None, "unknown", LOCAL_ENV, false)?;
    let declared = scope
        .rsplit('|')
        .next()
        .and_then(|s| s.strip_prefix("reset:"))
        .ok_or_else(invalid_ledger)?;
    if matches!(declared, "none" | "*") {
        return Ok(supplied);
    }
    let boundary = declared.parse::<i64>().map_err(|_| invalid_ledger())?;
    if supplied.is_some_and(|provided| provided != boundary) {
        return Err(invalid_ledger());
    }
    Ok(Some(boundary))
}

impl OrchestrationStore {
    /// Enumerate every policy that can cover this actual execution. Explicit
    /// scope adds a ceiling; it never replaces the global dimensions.
    pub(super) fn matching_budget_scopes(
        &self,
        run: Option<&str>,
        agent: &str,
        environment: &str,
        explicit: Option<&str>,
    ) -> Result<Vec<String>, OrchestrationError> {
        let gemini = agent == "ACP · Gemini" && self.reviewed_gemini(run, None)?;
        let policies: Vec<String> = self
            .conn
            .prepare(
                "SELECT scope_key FROM budget_reservations WHERE state='policy' ORDER BY scope_key",
            )
            .and_then(|mut stmt| {
                stmt.query_map([], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()
            })
            .map_err(|e| store_err("read configured budget dimensions", e))?;
        let mut result = Vec::new();
        for key in policies {
            let applies = if Some(key.as_str()) == explicit {
                true
            } else if key.starts_with("acct:") {
                full_scope_matches(&key, run, agent, environment, gemini)?
            } else if key.starts_with("account:") {
                // Include every possible account until the managed claim binds its proof.
                true
            } else if let Some(source) = key
                .strip_prefix("source:")
                .or_else(|| key.strip_prefix("provider:"))
                .or_else(|| key.strip_prefix("src:"))
            {
                source_matches(agent, source, gemini)
            } else if let Some(env) = key
                .strip_prefix("env:")
                .or_else(|| key.strip_prefix("environment:"))
            {
                env == "*" || env == environment
            } else if let Some(r) = key.strip_prefix("run:") {
                r == "*" || run == Some(r)
            } else {
                false
            };
            if applies {
                result.push(key);
            }
        }
        Ok(result)
    }

    /// For a resume use the persisted environment chosen by Core. For a fresh
    /// claim, local is currently the only dispatch launch environment.
    pub(super) fn dispatch_budget_environment(
        &self,
        task: &str,
        dispatch: &str,
    ) -> Result<String, OrchestrationError> {
        Ok(self
            .conn
            .query_row(
                "SELECT environment_id FROM dispatches WHERE id=?1 AND task_id=?2",
                params![dispatch, task],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| store_err("resolve budget environment", e))?
            .unwrap_or_else(|| LOCAL_ENV.to_string()))
    }

    /// Host-side preflight for a pending automated execution. The mandatory
    /// scope is separately validated, then every applicable ceiling is checked.
    pub(super) fn automation_budget_available(
        &self,
        explicit: &str,
        trigger_scope: &str,
        agent: &str,
        estimate: u128,
        now: i64,
    ) -> Result<bool, OrchestrationError> {
        let origin = explicit.strip_prefix("run:");
        let mut scopes = self.matching_budget_scopes(origin, agent, LOCAL_ENV, Some(explicit))?;
        if !scopes.iter().any(|scope| scope == explicit) {
            return Ok(false);
        }
        scopes.extend(self.matching_budget_scopes(
            origin,
            agent,
            LOCAL_ENV,
            Some(trigger_scope),
        )?);
        scopes.sort_unstable();
        scopes.dedup();
        let account = match self.template_billing_account(trigger_scope, agent, now) {
            Ok(account) => account,
            Err(e)
                if matches!(
                    e.code,
                    super::contract::ErrorCode::ScopeDenied
                        | super::contract::ErrorCode::ToolUnavailable
                ) =>
            {
                return Ok(false);
            }
            Err(e) => return Err(e),
        };
        for scope in scopes {
            if requires_account_attestation(&scope) {
                let Some(account) = account.as_deref() else {
                    return Ok(false);
                };
                if scope != explicit && !super::billing_admission::applies(&scope, account) {
                    continue;
                }
            }
            let status = self.query_budget_status(&scope)?;
            let limit = parse_nano(&status.limit_nano)?;
            if status.previous_period_unresolved
                || status.reset_at_ms.is_some_and(|reset| reset <= now)
                || parse_nano(&status.total_committed_nano)?
                    .checked_add(estimate)
                    .is_none_or(|needed| needed > limit)
            {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
