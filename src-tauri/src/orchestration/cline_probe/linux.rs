//! A single in-memory review, scoped to the initiating desktop subscription.
//! Keep running slots until the namespace owner returns an exit proof.
use super::{
    AUTHORITY, AuthenticatedPrincipal, OrchestrationError, OrchestrationRequest,
    OrchestrationService, denied,
};
use crate::orchestration::{admission, host_probe};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[cfg(test)]
mod hosted;
mod process;
mod program;
#[cfg(test)]
mod tests;
mod wire;

type Result<T> = std::result::Result<T, OrchestrationError>;
const REVIEW_TTL: Duration = Duration::from_secs(90);
const READ_LIMIT: Duration = Duration::from_secs(60);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Frame {
    generation: String,
    subscription_id: String,
    operation_id: String,
    cline_acp: Action,
}

#[derive(Deserialize)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Action {
    Review {},
    Cancel {},
    Open {
        review_id: String,
        program_ref: String,
        approved: bool,
        check_plan: bool,
    },
}

#[derive(Clone, PartialEq, Eq)]
struct Scope {
    subscription: String,
    operation: String,
    epoch: u64,
}

struct Owner<'a> {
    service: &'a OrchestrationService,
    scope: Scope,
}

impl Owner<'_> {
    fn with<T>(&self, action: impl FnOnce() -> Result<T>) -> Result<T> {
        if !self.service.is_primary_writer() || self.service.is_read_only() {
            return Err(denied());
        }
        let _gate = self.service.authority_guard(AUTHORITY, self.scope.epoch)?;
        self.service
            .with_owner_subscription(&self.scope.subscription, action)
    }

    fn current(&self) -> bool {
        self.with(|| Ok(())).is_ok()
    }
}

struct Ticket {
    scope: Scope,
    id: String,
    instant: Instant,
    program: program::Program,
}

#[derive(Default)]
enum Slot {
    #[default]
    Idle,
    Busy(Scope, CancellationToken),
    Reviewed(Box<Ticket>),
    // Never retry an unknown process lifetime with another review.
    Quarantined,
}

#[derive(Default)]
pub(super) struct Controller(Mutex<Slot>);

impl Controller {
    pub(super) fn revoke(&self, subscription: Option<&str>) {
        if let Ok(mut slot) = self.0.lock() {
            let affected = |scope: &Scope| subscription.is_none_or(|s| scope.subscription == s);
            match &*slot {
                Slot::Busy(scope, stop) if affected(scope) => stop.cancel(),
                Slot::Reviewed(ticket) if affected(&ticket.scope) => *slot = Slot::Idle,
                _ => {}
            }
        }
    }

    fn update<T>(&self, f: impl FnOnce(&mut Slot) -> Result<T>) -> Result<T> {
        let mut slot = self.0.lock().map_err(|_| denied())?;
        if matches!(&*slot, Slot::Reviewed(ticket) if ticket.instant.elapsed() >= REVIEW_TTL) {
            *slot = Slot::Idle;
        }
        f(&mut slot)
    }

    fn cancel(&self, expected: &Scope) -> Result<Value> {
        self.update(|slot| {
            let status = match &*slot {
                Slot::Busy(scope, stop) if scope == expected => {
                    stop.cancel();
                    "cancelRequested"
                }
                Slot::Reviewed(ticket) if &ticket.scope == expected => {
                    *slot = Slot::Idle;
                    "discarded"
                }
                Slot::Quarantined => "quarantined",
                _ => "notActive",
            };
            Ok(json!({"status":status}))
        })
    }

    // Locks are never held over file reads, namespace checks or protocol I/O.
    fn review(
        &self,
        owner: &Owner<'_>,
        prepare: impl FnOnce(&Owner<'_>, &dyn Fn() -> bool) -> program::Preparation,
    ) -> Result<Value> {
        let stop = CancellationToken::new();
        let busy = owner.with(|| {
            self.update(|slot| {
                match &*slot {
                    Slot::Quarantined => return Ok(Some("quarantined")),
                    Slot::Busy(..) => return Ok(Some("busy")),
                    Slot::Reviewed(ticket)
                        if ticket.scope.subscription != owner.scope.subscription =>
                    {
                        return Ok(Some("busy"));
                    }
                    _ => {}
                }
                *slot = Slot::Busy(owner.scope.clone(), stop.clone());
                Ok(None)
            })
        })?;
        if let Some(status) = busy {
            return Ok(json!({"status":status}));
        }
        let start = Instant::now();
        let prepared = prepare(owner, &|| {
            !stop.is_cancelled() && start.elapsed() < READ_LIMIT && owner.current()
        });
        let publish = owner.with(|| {
            self.update(|slot| {
                if !matches!(&*slot,Slot::Busy(scope,_) if scope==&owner.scope) {
                    return Err(denied());
                }
                *slot = Slot::Idle;
                if stop.is_cancelled() {
                    return Ok(json!({"status":"cancelled"}));
                }
                if start.elapsed() >= READ_LIMIT {
                    return Ok(json!({"status":"readTimeout"}));
                }
                match prepared {
                    program::Preparation::Missing => Ok(json!({"status":"unconfigured"})),
                    program::Preparation::Mismatch => Ok(json!({"status":"programMismatch"})),
                    program::Preparation::Ready(program) => {
                        let id = Uuid::new_v4().to_string();
                        let result =
                            json!({"status":"review","review":program.summary(&id,REVIEW_TTL)});
                        *slot = Slot::Reviewed(Box::new(Ticket {
                            scope: owner.scope.clone(),
                            id,
                            instant: Instant::now(),
                            program,
                        }));
                        Ok(result)
                    }
                }
            })
        });
        if publish.is_err() {
            self.finish(&owner.scope, false)?;
        }
        publish
    }

    fn finish(&self, expected: &Scope, unknown_exit: bool) -> Result<()> {
        self.update(|slot| {
            if matches!(&*slot,Slot::Busy(scope,_) if scope==expected) {
                *slot = if unknown_exit {
                    Slot::Quarantined
                } else {
                    Slot::Idle
                };
            }
            Ok(())
        })
    }

    fn open(
        &self,
        owner: &Owner<'_>,
        action: &Action,
        run: impl FnOnce(&Owner<'_>, &program::Program, bool, &CancellationToken) -> process::Outcome,
    ) -> Result<Value> {
        let Action::Open {
            review_id,
            program_ref,
            approved: true,
            check_plan,
        } = action
        else {
            return Err(denied());
        };
        let stop = CancellationToken::new();
        let ticket = owner.with(|| {
            self.update(|slot| {
                let Slot::Reviewed(ticket) = &*slot else {
                    return Err(denied());
                };
                if ticket.scope != owner.scope
                    || &ticket.id != review_id
                    || &ticket.program.reference != program_ref
                {
                    return Err(denied());
                }
                let Slot::Reviewed(ticket) =
                    std::mem::replace(slot, Slot::Busy(owner.scope.clone(), stop.clone()))
                else {
                    return Err(denied());
                };
                Ok(ticket)
            })
        })?;
        let outcome = run(owner, &ticket.program, *check_plan, &stop);
        // Release (or fence) even when the subscription or Vault vanished.
        self.finish(&owner.scope, outcome.exit == process::Exit::Unconfirmed)?;
        let receipt = outcome.receipt(stop.is_cancelled());
        Ok(json!({"status":"completed","receipt":{
            "reviewId":review_id,"programRef":program_ref,"checkPlan":check_plan,
            "observation":receipt
        }}))
    }
}

pub(super) fn execute(
    service: &OrchestrationService,
    principal: &AuthenticatedPrincipal,
    request: &OrchestrationRequest,
    epoch: u64,
) -> Result<(u64, Value)> {
    checked(
        service,
        principal,
        request,
        epoch,
        program::prepare,
        process::run,
    )
}

fn checked(
    service: &OrchestrationService,
    principal: &AuthenticatedPrincipal,
    request: &OrchestrationRequest,
    epoch: u64,
    prepare: impl FnOnce(&Owner<'_>, &dyn Fn() -> bool) -> program::Preparation,
    run: impl FnOnce(&Owner<'_>, &program::Program, bool, &CancellationToken) -> process::Outcome,
) -> Result<(u64, Value)> {
    if !request.requests_cline_probe()
        || !host_probe::eligible(principal)
        || principal.subject != "desktop-human"
        || principal.run_id.is_some()
        || principal.epoch.is_some()
    {
        return Err(denied());
    }
    let frame: Frame = serde_json::from_value(request.params.clone()).map_err(|_| denied())?;
    let nonce = Uuid::parse_str(&frame.operation_id).map_err(|_| denied())?;
    if frame.generation != service.generation()
        || frame.operation_id != nonce.to_string()
        || nonce.get_version_num() != 4
        || nonce.get_variant() != uuid::Variant::RFC4122
        || frame.subscription_id.len() > 128
    {
        return Err(denied());
    }
    let owner = Owner {
        service,
        scope: Scope {
            subscription: frame.subscription_id,
            operation: frame.operation_id,
            epoch,
        },
    };
    let snapshot = || {
        let store = service.store_guard()?;
        admission::authorize(&store, principal, request)?;
        owner.with(|| store.watermark_seq().map_err(|_| denied()))
    };
    snapshot()?;
    let manager = &service.cline_probe.inner;
    let mut result = match &frame.cline_acp {
        Action::Review {} => manager.review(&owner, prepare)?,
        Action::Cancel {} => owner.with(|| manager.cancel(&owner.scope))?,
        action @ Action::Open { .. } => manager.open(&owner, action, run)?,
    };
    result["generation"] = json!(frame.generation);
    result["subscriptionId"] = json!(owner.scope.subscription);
    result["operationId"] = json!(owner.scope.operation);
    Ok((snapshot()?, result))
}
