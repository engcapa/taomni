//! Source-specific owner-only boundary. No worker grant, target or connection.
use super::{
    contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest},
    owner_inventory::{self, CHECKS, Observation, Release, Result, Source, denied},
    policy::GrantScope,
    service::OrchestrationService,
    store::OrchestrationStore,
};
#[cfg(test)]
use super::{
    owner_inventory::{COMMAND, Stage},
    store::now_ms,
};
use crate::kernel_registry::Failure;
use crate::nettools::Inventory;
use serde_json::{Value, json};
#[cfg(test)]
use std::time::{Duration, Instant};
#[cfg(test)]
use uuid::Uuid;
#[cfg(test)]
mod tests;

pub(super) const ACTION: &str = "nettools.interface_summary";
const POLICY: &str = "nettools.owner.interface_summary.v1";
pub(super) type Pending = owner_inventory::Pending<Inventory>;

pub(super) fn advertised(owner: &OrchestrationService, label: &str) -> bool {
    owner_inventory::advertised(owner, label)
}

impl Source for Inventory {
    const ACTION: &'static str = super::interface_inventory::ACTION;
    const LIMIT: usize = crate::nettools::LIMIT;
    const MARKER: &'static str = "interfaceSummaryAdmitted";
    const RELEASE: Release = Release::Summarize;
    const FIELD: &'static str = "counts";
    const POLICY: &'static str = super::interface_inventory::POLICY;

    fn consent() -> String {
        json!({"action":ACTION,"desktopOnly":true,"checkLimit":CHECKS,"aggregateOnly":true,"activeProbe":false}).to_string()
    }
    fn error(reason: Failure) -> OrchestrationError {
        let key = match reason {
            Failure::Unavailable => "orch.error.interfacesUnavailable",
            Failure::Limit => "orch.error.interfacesLimit",
            Failure::Changed => "orch.error.interfacesChanged",
            Failure::Revoked => return denied(),
        };
        OrchestrationError::new(ErrorCode::ToolUnavailable, false, key)
    }
    fn read(live: &dyn Fn() -> bool) -> Observation<Self> {
        crate::nettools::read(live)
    }
    fn valid(&self) -> bool {
        self.counts.valid()
    }
    fn fingerprint(&self) -> [u8; 32] {
        self.fingerprint
    }
    fn project(self) -> Value {
        json!(self.counts)
    }
    fn with_pending<R>(
        owner: &OrchestrationService,
        subscription: &str,
        action: impl FnOnce(&mut Pending) -> Result<R>,
    ) -> Result<R> {
        owner.with_owner_interface(subscription, action)
    }
}

pub(super) fn admit(
    store: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    params: &Value,
    grant: &GrantScope,
    epoch: u64,
    now: i64,
) -> Result<Value> {
    owner_inventory::admit::<Inventory>(store, principal, params, grant, epoch, now)
}

pub(super) fn finish(
    owner: &OrchestrationService,
    principal: &AuthenticatedPrincipal,
    request: &OrchestrationRequest,
    epoch: u64,
    marker: &Value,
) -> Result<Value> {
    owner_inventory::finish::<Inventory>(owner, principal, request, epoch, marker)
}

#[cfg(test)]
fn validate(principal: &AuthenticatedPrincipal, params: &Value, generation: &str) -> Result<()> {
    owner_inventory::validate::<Inventory>(principal, params, generation).map(|_| ())
}

#[cfg(test)]
fn collect(
    owner: &OrchestrationService,
    subscription: &str,
    id: &str,
    epoch: u64,
    compare: bool,
    read: impl FnOnce(&dyn Fn() -> bool) -> Observation<Inventory>,
) -> Result<Value> {
    owner_inventory::collect(owner, subscription, id, epoch, compare, read)
}
