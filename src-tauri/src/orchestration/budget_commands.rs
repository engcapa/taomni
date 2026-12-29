//! Human budget edits and bounded discovery of existing composite policies.
use super::contract::{
    AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest, PrincipalRole,
};
use super::dispatch_cmd::{DispatchHostContext, req_str};
use super::scheduler::store_err;
use super::store::OrchestrationStore;
use serde_json::{Value, json};

type Response = Result<(u64, Value, Option<&'static str>, String), OrchestrationError>;

fn composite_page(
    store: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    p: &Value,
) -> Response {
    if !super::domain_auth::is_desktop_human(principal)
        || principal.channel != "desktop:main"
        || principal.audience != "taomni.orchestration.desktop"
    {
        return Err(OrchestrationError::new(
            ErrorCode::HumanRequired,
            false,
            "orch.error.humanRequired",
        ));
    }
    let run = req_str(p, "compositeForRun")?;
    let active:bool=store.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM runs WHERE id=?1 AND coordinator_principal=?2 AND state='active')",
        rusqlite::params![run,principal.subject],|r|r.get(0)
    ).map_err(|e|store_err("read composite policy owner",e))?;
    if !active || run.contains('|') {
        return Err(OrchestrationError::new(
            ErrorCode::ScopeDenied,
            false,
            "orch.error.invalidBudget",
        ));
    }
    let after = p.get("after").and_then(Value::as_str).unwrap_or("");
    let mut scopes: Vec<String> = store
        .conn
        .prepare(
            "SELECT scope_key FROM budget_reservations
         WHERE state='policy' AND scope_key GLOB 'acct:*' AND scope_key>?1
         AND (instr(scope_key, '|run:' || ?2 || '|reset:')>0 OR instr(scope_key,'|run:*|reset:')>0)
         ORDER BY scope_key LIMIT 11",
        )
        .and_then(|mut stmt| {
            stmt.query_map(rusqlite::params![after, run], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()
        })
        .map_err(|e| store_err("list composite scopes", e))?;
    let more = scopes.len() > 10;
    scopes.truncate(10);
    Ok((
        store.watermark_seq().unwrap_or(0),
        json!({"runId":run,"scopes":scopes,"more":more}),
        None,
        run,
    ))
}

pub(super) fn dispatch(
    store: &mut OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    now: i64,
    host: &DispatchHostContext,
) -> Response {
    match req.command.as_str() {
        "budget.set" => {
            if principal.role != PrincipalRole::Human {
                return Err(OrchestrationError::new(
                    ErrorCode::HumanRequired,
                    false,
                    "orch.error.humanRequired",
                ));
            }
            let scope_key = req_str(&req.params, "scopeKey")?;
            let limit_nano: u128 = req_str(&req.params, "limitNano")?.parse().map_err(|_| {
                OrchestrationError::new(ErrorCode::InvalidInput, false, "orch.error.invalidBudget")
            })?;
            let reset_at = req
                .params
                .get("resetAtMs")
                .filter(|v| !v.is_null())
                .map(|v| {
                    v.as_i64().ok_or_else(|| {
                        OrchestrationError::new(
                            ErrorCode::InvalidInput,
                            false,
                            "orch.error.invalidBudget",
                        )
                    })
                })
                .transpose()?;
            if req.params.get("subscriptionBoundary").is_some()
                && (req.params.get("renewExpectedResetAtMs").is_none()
                    || req.params.get("renewalReview").is_none())
            {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidBudget",
                ));
            }
            let review = req.params.get("renewalReview");
            let carry = req.params.get("carryReview");
            if carry.is_some()
                && (review.is_none() || carry.and_then(Value::as_str).is_none_or(|v| v.len() != 64))
            {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidBudget",
                ));
            }
            if review.is_some() && req.params.get("renewExpectedResetAtMs").is_none() {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidBudget",
                ));
            }
            let inherit = req.params.get("inheritComposite");
            if inherit.is_some()
                && (inherit != Some(&Value::Bool(true))
                    || !scope_key.starts_with("acct:")
                    || req.params.get("renewExpectedResetAtMs").is_none())
            {
                return Err(OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidBudget",
                ));
            }
            if let Some(expected) = req.params.get("renewExpectedResetAtMs") {
                let expected = expected.as_i64().ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.invalidBudget",
                    )
                })?;
                let next = reset_at.ok_or_else(|| {
                    OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.invalidBudget",
                    )
                })?;
                // Renewal changes only the cycle, never the existing native
                // turn cap/strictness or account/provider/env selectors.
                if req.params.as_object().is_none_or(|p| {
                    p.keys().any(|k| {
                        !matches!(
                            k.as_str(),
                            "scopeKey"
                                | "limitNano"
                                | "resetAtMs"
                                | "renewExpectedResetAtMs"
                                | "inheritComposite"
                                | "renewalReview"
                                | "carryReview"
                                | "subscriptionBoundary"
                        )
                    })
                }) {
                    return Err(OrchestrationError::new(
                        ErrorCode::InvalidInput,
                        false,
                        "orch.error.invalidBudget",
                    ));
                }
                if host.vault_locked {
                    return Err(OrchestrationError::new(
                        ErrorCode::VaultLocked,
                        false,
                        "orch.error.vaultEpochChanged",
                    ));
                }
                // Compare and close under the same writer transaction. An
                // old client can only renew a never-used policy with no ledger.
                if !super::domain_auth::is_desktop_human(principal)
                    || principal.channel != "desktop:main"
                    || principal.audience != "taomni.orchestration.desktop"
                {
                    return Err(OrchestrationError::new(
                        ErrorCode::HumanRequired,
                        false,
                        "orch.error.humanRequired",
                    ));
                }
                let matches = match review {
                    Some(value) => {
                        let budget = store.query_budget_status(&scope_key)?;
                        let expected_review = super::run_budget::renewal_review(store, &budget)?;
                        value.as_str() == Some(expected_review.as_str())
                    }
                    None => store
                        .conn
                        .query_row(
                            "SELECT NOT EXISTS(SELECT 1 FROM budget_reservations
                            WHERE scope_key=?1 AND dispatch_id!='__policy__')
                         AND NOT EXISTS(SELECT 1 FROM budget_cycle_rollovers WHERE scope_key=?1)",
                            [&scope_key],
                            |r| r.get::<_, bool>(0),
                        )
                        .map_err(|e| store_err("verify unused budget policy", e))?,
                };
                if !matches {
                    return Err(OrchestrationError::new(
                        ErrorCode::PreviewStale,
                        false,
                        "orch.error.budgetClosingChanged",
                    ));
                }
                let boundary = super::billing_receipts::entitlement::boundary::check(
                    store,
                    host,
                    &req.params,
                    &scope_key,
                    expected,
                    next,
                    now,
                )?;
                if let Some(review) = carry.and_then(Value::as_str) {
                    if scope_key.starts_with("acct:") != inherit.is_some() {
                        return Err(OrchestrationError::new(
                            ErrorCode::InvalidInput,
                            false,
                            "orch.error.invalidBudget",
                        ));
                    }
                    store.renew_cycle(
                        principal,
                        &scope_key,
                        expected,
                        next,
                        limit_nano,
                        now,
                        Some(review),
                    )?;
                } else if inherit.is_some() {
                    store.inherit_composite_cycle(
                        principal, &scope_key, expected, next, limit_nano, now,
                    )?;
                } else {
                    store.renew_budget_policy(
                        principal, &scope_key, expected, next, limit_nano, now,
                    )?;
                }
                let seq = store.watermark_seq().unwrap_or(0);
                let mut receipt = super::run_budget::status(store, &scope_key)?;
                if let Some(boundary) = boundary {
                    boundary.record(store, &req.request_id, now, &mut receipt)?;
                }
                return Ok((seq, receipt, None, scope_key));
            }
            super::run_budget::configure(store, &scope_key, limit_nano, &req.params)?;
            store.set_budget_policy(&scope_key, limit_nano, reset_at, now)?;
            let seq = store.watermark_seq().unwrap_or(0);
            Ok((
                seq,
                json!({ "scopeKey": scope_key, "limitNano": limit_nano.to_string() }),
                None,
                scope_key,
            ))
        }
        "budget.status" => {
            if req.requests_budget_history() {
                let scope = req_str(&req.params, "scopeKey")?;
                let page = store.earlier_budget_history(
                    principal,
                    &scope,
                    &req.params,
                    host.vault_locked,
                )?;
                return Ok((
                    store
                        .watermark_seq()
                        .map_err(|e| super::scheduler::store_msg_err(&e))?,
                    page,
                    None,
                    scope,
                ));
            }
            if req.params.get("compositeForRun").is_some() {
                return composite_page(store, principal, &req.params);
            }
            let scope_key = req_str(&req.params, "scopeKey")?;
            let st = super::run_budget::status(store, &scope_key)?;
            let seq = store.watermark_seq().unwrap_or(0);
            Ok((
                seq,
                serde_json::to_value(st).unwrap_or(Value::Null),
                None,
                scope_key,
            ))
        }
        _ => Err(OrchestrationError::new(
            ErrorCode::InvalidInput,
            false,
            "orch.error.invalidBudget",
        )),
    }
}

#[cfg(test)]
#[path = "budget_commands_tests.rs"]
mod tests;
