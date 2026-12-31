//! The owner authorizes one display of fixed Linux registration names and
//! bounded comparisons while it remains visible. No Worker, device or path.
//! The regular domain writer commits a non-replayable fence. Discovery only
//! starts after confirming the original main subscription's private ticket.
use super::{
    command_authority::verify_live_mutation,
    contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest},
    domain_auth::authorize_domain_action,
    policy::{GrantScope, SensitivityLabel},
    service::OrchestrationService,
    store::{OrchestrationStore, now_ms},
};
use crate::serial::{Failure, Inventory, LIMIT};
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use uuid::Uuid;

#[cfg(test)]
mod tests;

pub(super) const ACTION: &str = "serial.list";
const COMMAND: &str = "domain.execute";
const TTL_MS: i64 = 30_000;
const CHECKS: u8 = 9;
const INTERVAL_MS: i64 = 3_000;
const POLICY: &str = "serial.owner.kernel_registrations.v1";
type Result<T> = std::result::Result<T, OrchestrationError>;

fn denied() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::ScopeDenied, false, "orch.error.scopeDenied")
}
fn unavailable(reason: Failure) -> OrchestrationError {
    let key = match reason {
        Failure::Unavailable => "orch.error.serialUnavailable",
        Failure::Changed => "orch.error.serialChanged",
        Failure::Limit => "orch.error.serialLimit",
        Failure::Revoked => return denied(),
    };
    OrchestrationError::new(ErrorCode::ToolUnavailable, false, key)
}

// Advertising the request type never probes live kernel registrations.
pub(super) fn advertised(owner: &OrchestrationService, label: &str) -> bool {
    cfg!(target_os = "linux")
        && label == "main"
        && owner.is_primary_writer()
        && !owner.is_read_only()
        && !owner.is_vault_locked()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request {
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
    Check {
        review: String,
    },
    Cancel {
        review: String,
    },
}

fn validate(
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
    if request.action != ACTION
        || request.generation != generation
        || id.len() != 32
        || !Uuid::parse_str(id)
            .is_ok_and(|s| s.get_version_num() == 4 && s.simple().to_string() == id)
    {
        return Err(denied());
    }
    match &request.command {
        Command::Review {} => {}
        Command::List {
            confirmed: false, ..
        }
        | Command::List {
            compare_while_visible: false,
            ..
        } => return Err(denied()),
        Command::List { review, .. } | Command::Check { review } | Command::Cancel { review } => {
            if !Uuid::parse_str(review)
                .is_ok_and(|u| u.get_version_num() == 4 && u.to_string() == *review)
            {
                return Err(denied());
            }
        }
    }
    Ok(request)
}

pub(super) fn admit(
    store: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    params: &Value,
    grant: &GrantScope,
    epoch: u64,
    now: i64,
) -> Result<Value> {
    validate(principal, params, store.generation())?;
    if grant.worktree_root.is_some() {
        return Err(denied());
    }
    authorize_domain_action(
        store,
        grant,
        ACTION,
        &[SensitivityLabel::Internal],
        "local:desktop",
        None,
        epoch,
        now,
    )?;
    Ok(json!({"serialInventoryAdmitted":true}))
}

#[derive(Clone, Copy)]
enum Stage {
    Waiting,
    Reading,
    Visible {
        fingerprint: [u8; 32],
        remaining: u8,
        last: Instant,
        authorized: i64,
    },
}
struct Review {
    id: String,
    epoch: u64,
    started: i64,
    until: Instant,
    operation: String,
    stage: Stage,
}

// Owned by one subscription record. Dropping that record invalidates any
// in-flight read and discards its private comparison state.
#[derive(Default)]
pub(super) struct Pending(Option<Review>);
impl Pending {
    fn offer(&mut self, epoch: u64) -> Value {
        let item = Review {
            id: Uuid::new_v4().to_string(),
            epoch,
            started: now_ms(),
            until: Instant::now() + Duration::from_millis(TTL_MS as u64),
            operation: Uuid::new_v4().to_string(),
            stage: Stage::Waiting,
        };
        let view = json!({"review":item.id,"expiresAtMs":item.started+TTL_MS,"limit":LIMIT,
            "checkLimit":CHECKS,"intervalMs":INTERVAL_MS});
        self.0 = Some(item);
        view
    }

    fn active(&mut self, id: &str, epoch: u64) -> Result<&mut Review> {
        self.0
            .as_mut()
            .filter(|item| {
                item.id == id
                    && item.epoch == epoch
                    && Instant::now() < item.until
                    && (item.started..item.started + TTL_MS).contains(&now_ms())
            })
            .ok_or_else(denied)
    }

    fn cancel(&mut self, id: &str, epoch: u64) {
        self.0.take_if(|item| item.id == id && item.epoch == epoch);
    }

    fn claim(&mut self, id: &str, epoch: u64, compare: bool) -> Result<Claim> {
        let item = self.active(id, epoch)?;
        let (previous, authorized) = match (compare, item.stage) {
            (false, Stage::Waiting) => (None, now_ms()),
            (
                true,
                Stage::Visible {
                    fingerprint,
                    remaining,
                    last,
                    authorized,
                },
            ) if remaining > 0 && last.elapsed() >= Duration::from_millis(INTERVAL_MS as u64) => {
                (Some((fingerprint, remaining - 1)), authorized)
            }
            _ => return Err(denied()),
        };
        item.stage = Stage::Reading;
        Ok(Claim {
            previous,
            operation: item.operation.clone(),
            authorized,
        })
    }
}

struct Claim {
    previous: Option<([u8; 32], u8)>,
    operation: String,
    authorized: i64,
}

impl Claim {
    // Journal the owner's consent before discovery, not a count, device,
    // subscription, result or proof of successful delivery.
    fn record(&self, store: &OrchestrationStore) -> Result<()> {
        let changed = store
            .conn
            .execute(
                "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
             SELECT ?1,'desktop:main',?2,'authorized',?3,?4 WHERE NOT EXISTS
             (SELECT 1 FROM audit_log WHERE operation_id=?1)",
                rusqlite::params![self.operation, POLICY, Self::summary(), self.authorized],
            )
            .map_err(|_| denied())?;
        if changed != 1 {
            return Err(denied());
        }
        self.verify(store)
    }

    fn summary() -> String {
        json!({"action":ACTION,"desktopOnly":true,"checkLimit":CHECKS,"readDevice":false})
            .to_string()
    }

    fn verify(&self, store: &OrchestrationStore) -> Result<()> {
        let ok: bool = store
            .conn
            .query_row(
                "SELECT count(*)=1 AND count(CASE WHEN actor='desktop:main' AND policy=?2
              AND decision='authorized' AND result=?3 AND created_at=?4
              THEN 1 END)=1 FROM audit_log WHERE operation_id=?1",
                rusqlite::params![self.operation, POLICY, Self::summary(), self.authorized],
                |row| row.get(0),
            )
            .map_err(|_| denied())?;
        if !ok || now_ms() < self.authorized {
            return Err(denied());
        }
        Ok(())
    }

    fn publish(&self, item: &mut Review, observed: Inventory) -> Result<Value> {
        if !matches!(item.stage, Stage::Reading)
            || item.operation != self.operation
            || observed.names.len() > LIMIT
        {
            return Err(denied());
        }
        let expires = item.started + TTL_MS;
        let (remaining, result) = if let Some((expected, remaining)) = self.previous {
            if expected != observed.fingerprint {
                return Err(unavailable(Failure::Changed));
            }
            (
                remaining,
                json!({"review":item.id,"expiresAtMs":expires,"current":true,"checksLeft":remaining}),
            )
        } else {
            (
                CHECKS,
                json!({"review":item.id,"expiresAtMs":expires,"names":observed.names}),
            )
        };
        item.stage = Stage::Visible {
            fingerprint: observed.fingerprint,
            remaining,
            last: Instant::now(),
            authorized: self.authorized,
        };
        Ok(result)
    }
}

fn collect(
    owner: &OrchestrationService,
    subscription: &str,
    id: &str,
    epoch: u64,
    compare: bool,
    read: impl FnOnce(&dyn Fn() -> bool) -> std::result::Result<Inventory, Failure>,
) -> Result<Value> {
    let claim = {
        let _gate = owner.authority_guard(COMMAND, epoch)?;
        owner.with_owner_serial(subscription, |p| p.claim(id, epoch, compare))?
    };
    let check = || {
        verify_live_mutation(owner, COMMAND, epoch)?;
        if !owner.is_primary_writer() || owner.is_read_only() {
            return Err(denied());
        }
        owner.with_owner_serial(subscription, |p| {
            let item = p.active(id, epoch)?;
            if !matches!(item.stage, Stage::Reading) || item.operation != claim.operation {
                return Err(denied());
            }
            Ok(())
        })
    };
    let result = (|| {
        check()?;
        if compare {
            let store = owner.store_guard()?;
            claim.verify(&store)?;
        } else {
            owner.commit_admitted(COMMAND, epoch, |store| {
                check()?;
                claim.record(store)
            })?;
        }
        check()?;
        // No authority lock, database transaction or subscription lock
        // may be held while traversing the fixed kernel metadata tree.
        let snapshot = read(&|| check().is_ok()).map_err(unavailable)?;
        let store = owner.store_guard()?;
        claim.verify(&store)?;
        let _gate = owner.authority_guard(COMMAND, epoch)?;
        check()?;
        owner.with_owner_serial(subscription, |p| {
            claim.publish(p.active(id, epoch)?, snapshot)
        })
    })();
    if result.is_err() {
        let _ = owner.with_owner_serial(subscription, |p| {
            p.cancel(id, epoch);
            Ok(())
        });
    }
    result
}

pub(super) fn finish(
    owner: &OrchestrationService,
    principal: &AuthenticatedPrincipal,
    request: &OrchestrationRequest,
    epoch: u64,
    marker: &Value,
) -> Result<Value> {
    if marker != &json!({"serialInventoryAdmitted":true}) || request.command != COMMAND {
        return Err(denied());
    }
    let input = validate(principal, &request.params, owner.generation())?;
    verify_live_mutation(owner, COMMAND, epoch)?;
    if !cfg!(target_os = "linux") {
        return Err(unavailable(Failure::Unavailable));
    }
    if !advertised(owner, "main") {
        return Err(denied());
    }
    let subscription = &input.subscription_id;
    let mut result = match input.command {
        Command::Review {} => {
            let _gate = owner.authority_guard(COMMAND, epoch)?;
            owner.with_owner_serial(subscription, |p| Ok(p.offer(epoch)))?
        }
        Command::List { review, .. } => collect(
            owner,
            subscription,
            &review,
            epoch,
            false,
            crate::serial::read,
        )?,
        Command::Check { review } => collect(
            owner,
            subscription,
            &review,
            epoch,
            true,
            crate::serial::read,
        )?,
        Command::Cancel { review } => {
            let _gate = owner.authority_guard(COMMAND, epoch)?;
            owner.with_owner_serial(subscription, |p| {
                p.cancel(&review, epoch);
                Ok(json!({"review":review,"cancelled":true}))
            })?
        }
    };
    result["action"] = json!(ACTION);
    result["generation"] = json!(owner.generation());
    result["subscriptionId"] = json!(subscription);
    Ok(result)
}
