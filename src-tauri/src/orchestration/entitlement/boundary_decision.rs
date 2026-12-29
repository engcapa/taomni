//! Validate the complete decision again inside the budget write transaction.
use super::{
    Context, Coverage, Member, OrchestrationStore, Result, Target, Trigger, scope_evidence,
};
use crate::orchestration::{
    contract::{ErrorCode, OrchestrationError},
    dispatch_cmd::DispatchHostContext,
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};

fn outdated() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::PreviewStale,
        false,
        "orch.error.budgetClosingChanged",
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Decision {
    run_id: Option<String>,
    trigger: Option<Trigger>,
    coverage: Option<Coverage>,
    review: String,
    confirmed: bool,
    accounts: Option<Vec<Member>>,
}

pub(in crate::orchestration) struct Accepted {
    review: String,
    audit: String,
    local: Option<Value>,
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
    if raw.get("batch").is_some() {
        let sealed = host.period_approval.as_ref().ok_or_else(outdated)?;
        if host.vault_locked
            || host.data_dir.is_none()
            || s.conn.is_autocommit()
            || (scope.starts_with("acct:")
                && (params["inheritComposite"] != true || raw["accountScope"] != true))
            || (!scope.starts_with("acct:")
                && (params.get("inheritComposite").is_some() || raw.get("accountScope").is_some()))
        {
            return Err(outdated());
        }
        let (review, audit, local) = sealed
            .accept(s, host, params, scope, reset, next, now)
            .ok_or_else(outdated)?;
        return Ok(Some(Accepted {
            review,
            audit,
            local,
        }));
    }
    if raw.get("accounts").is_some_and(|rows| {
        rows.as_array()
            .is_none_or(|a| !(2..=scope_evidence::MAX_ACCOUNTS).contains(&a.len()))
    }) {
        return Err(outdated());
    }
    let choice: Decision = serde_json::from_value(raw.clone()).map_err(|_| outdated())?;
    let target = match (&choice.run_id, &choice.trigger) {
        (Some(run), None) if raw.get("trigger").is_none() && raw.get("coverage").is_none() => {
            Target::Run(run)
        }
        (None, Some(trigger)) if raw.get("runId").is_none() && choice.coverage.is_some() => {
            Target::Trigger(trigger)
        }
        _ => return Err(outdated()),
    };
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
        target,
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
        || selection.coverage != choice.coverage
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
        local: None,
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
        let policy = if let Some(local) = &self.local {
            receipt["subscriptionRollover"] = local.clone();
            if local["accountScope"] == true
                && local["runs"].is_u64()
                && local["projects"].is_u64()
                && local["logins"].is_u64()
            {
                if local["sharedCycles"].is_u64() && local["revisions"].is_u64() {
                    "billing.subscription.account-shared-cycles.v1"
                } else {
                    "billing.subscription.account-project-rotations.v1"
                }
            } else if local["accountScope"] == true
                && local["runs"].is_u64()
                && local["projects"].is_u64()
            {
                "billing.subscription.account-projects.v1"
            } else if local["accountScope"] == true && local["runs"].is_u64() {
                "billing.subscription.account-runs.v1"
            } else if local["accountScope"] == true {
                "billing.subscription.account-rollover.v1"
            } else {
                "billing.subscription.local-rollover.v1"
            }
        } else {
            "billing.subscription.boundary.v1"
        };
        s.conn
            .execute(
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
             VALUES(?1,'desktop:main',?4,'confirmed',?2,?3)",
                params![id, self.audit, now, policy],
            )
            .map_err(|_| outdated())?;
        receipt["subscriptionBoundaryReview"] = json!(self.review);
        Ok(())
    }
}
