//! A registration list and an aggregate have separate command types,
//! action IDs, audit policies and approval slots, even in the same window.
use super::Result;
use super::{COMMAND, Release, Source, advertised, collect, denied};
use crate::kernel_registry::Failure;
use crate::orchestration::{
    command_authority::verify_live_mutation,
    contract::{AuthenticatedPrincipal, OrchestrationRequest},
    domain_auth::authorize_domain_action,
    policy::{GrantScope, SensitivityLabel},
    service::OrchestrationService,
    store::OrchestrationStore,
};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration) struct Request {
    action: String,
    generation: String,
    subscription_id: String,
    command: Command,
}
#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Command {
    Review {},
    List {
        review: String,
        confirmed: bool,
        compare_while_visible: bool,
    },
    Summarize {
        review: String,
        confirmed: bool,
        compare_while_visible: bool,
    },
    Check {
        review: String,
    },
    Cancel {
        review: String,
    },
}

pub(in crate::orchestration) fn validate<S: Source>(
    principal: &AuthenticatedPrincipal,
    params: &Value,
    generation: &str,
) -> Result<Request> {
    if principal != &AuthenticatedPrincipal::desktop_human("main", principal.authenticated_at_ms) {
        return Err(denied());
    }
    let request: Request = serde_json::from_value(params.clone()).map_err(|_| denied())?;
    let id = request
        .subscription_id
        .strip_prefix("sub-")
        .ok_or_else(denied)?;
    if request.action != S::ACTION
        || request.generation != generation
        || id.len() != 32
        || !Uuid::parse_str(id)
            .is_ok_and(|s| s.get_version_num() == 4 && s.simple().to_string() == id)
    {
        return Err(denied());
    }
    match (S::RELEASE, &request.command) {
        (_, Command::Review {}) => {}
        (
            Release::List,
            Command::List {
                review,
                confirmed: true,
                compare_while_visible: true,
            },
        )
        | (
            Release::Summarize,
            Command::Summarize {
                review,
                confirmed: true,
                compare_while_visible: true,
            },
        )
        | (_, Command::Check { review })
        | (_, Command::Cancel { review }) => {
            if !Uuid::parse_str(review)
                .is_ok_and(|u| u.get_version_num() == 4 && u.to_string() == *review)
            {
                return Err(denied());
            }
        }
        _ => return Err(denied()),
    }
    Ok(request)
}

fn marker<S: Source>() -> Value {
    json!({(S::MARKER):true})
}

pub(in crate::orchestration) fn admit<S: Source>(
    store: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    params: &Value,
    grant: &GrantScope,
    epoch: u64,
    now: i64,
) -> Result<Value> {
    validate::<S>(principal, params, store.generation())?;
    if grant.worktree_root.is_some() {
        return Err(denied());
    }
    authorize_domain_action(
        store,
        grant,
        S::ACTION,
        &[SensitivityLabel::Internal],
        "local:desktop",
        None,
        epoch,
        now,
    )?;
    Ok(marker::<S>())
}

pub(in crate::orchestration) fn finish<S: Source>(
    owner: &OrchestrationService,
    principal: &AuthenticatedPrincipal,
    request: &OrchestrationRequest,
    epoch: u64,
    received: &Value,
) -> Result<Value> {
    if received != &marker::<S>() || request.command != COMMAND {
        return Err(denied());
    }
    let input = validate::<S>(principal, &request.params, owner.generation())?;
    verify_live_mutation(owner, COMMAND, epoch)?;
    if !cfg!(target_os = "linux") {
        return Err(S::error(Failure::Unavailable));
    }
    if !advertised(owner, "main") {
        return Err(denied());
    }
    let subscription = &input.subscription_id;
    let mut result = match input.command {
        Command::Review {} => {
            let _gate = owner.authority_guard(COMMAND, epoch)?;
            S::with_pending(owner, subscription, |p| Ok(p.offer(epoch)))?
        }
        Command::List { review, .. } | Command::Summarize { review, .. } => {
            collect(owner, subscription, &review, epoch, false, S::read)?
        }
        Command::Check { review } => collect(owner, subscription, &review, epoch, true, S::read)?,
        Command::Cancel { review } => {
            let _gate = owner.authority_guard(COMMAND, epoch)?;
            S::with_pending(owner, subscription, |p| {
                p.cancel(&review, epoch);
                Ok(json!({"review":review,"cancelled":true}))
            })?
        }
    };
    result["action"] = json!(S::ACTION);
    result["generation"] = json!(owner.generation());
    result["subscriptionId"] = json!(subscription);
    Ok(result)
}
