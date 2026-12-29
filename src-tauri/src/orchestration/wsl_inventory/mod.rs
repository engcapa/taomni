//! Desktop-only WSL inventory. The domain writer commits the normal
//! non-replayable read fence. Discovery and registration checks then run on
//! the existing blocking IPC worker without holding a database transaction.
use super::{
    command_authority::verify_live_mutation,
    contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest},
    domain_auth::{authorize_domain_action, is_desktop_human},
    policy::{GrantScope, SensitivityLabel},
    service::OrchestrationService,
    store::{OrchestrationStore, now_ms},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use uuid::Uuid;

#[cfg(any(test, all(windows, target_arch = "x86_64")))]
mod names;
#[cfg(all(windows, target_arch = "x86_64"))]
mod native;
#[cfg(test)]
mod tests;

pub(super) const ACTION: &str = "wsl.list";
const COMMAND: &str = "domain.execute";
const LIFETIME: i64 = 30_000;
type Result<T> = std::result::Result<T, OrchestrationError>;

fn denied() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::ScopeDenied, false, "orch.error.wslListDenied")
}
fn unavailable() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ToolUnavailable,
        false,
        "orch.error.wslListUnavailable",
    )
}
pub(super) fn available() -> bool {
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        native::available()
    }
    #[cfg(not(all(windows, target_arch = "x86_64")))]
    {
        false
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    generation: String,
    action: String,
    command: Command,
}
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
enum Command {
    Review {},
    List { review: String, confirmed: bool },
    Cancel { review: String },
}

fn validate(
    principal: &AuthenticatedPrincipal,
    params: &Value,
    generation: &str,
) -> Result<Command> {
    if !is_desktop_human(principal)
        || principal.channel != "desktop:main"
        || principal.subject != "desktop-human"
        || principal.device_id.as_deref() != Some("local-desktop")
        || principal.audience != "taomni.orchestration.desktop"
        || principal.run_id.is_some()
        || principal.epoch.is_some()
    {
        return Err(denied());
    }
    let request: Request = serde_json::from_value(params.clone()).map_err(|_| denied())?;
    if request.generation != generation || request.action != ACTION {
        return Err(denied());
    }
    match &request.command {
        Command::List {
            confirmed: false, ..
        } => return Err(denied()),
        Command::List { review, .. } | Command::Cancel { review } => {
            if !Uuid::parse_str(review)
                .is_ok_and(|r| r.get_version_num() == 4 && r.to_string() == *review)
            {
                return Err(denied());
            }
        }
        _ => {}
    }
    Ok(request.command)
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
    // This marker is neither a review token nor a data-bearing result.
    // domain_replay stores only a non-replayable authorization fence.
    Ok(json!({"wslInventoryAdmitted":true}))
}

struct Review {
    id: String,
    epoch: u64,
    expires_at: i64,
    until: Instant,
    claimed: AtomicBool,
    cancelled: AtomicBool,
}
impl Review {
    fn check(&self, owner: &OrchestrationService) -> Result<()> {
        if self.cancelled.load(Ordering::Acquire)
            || self.expires_at <= now_ms()
            || self.until <= Instant::now()
            || !owner.is_primary_writer()
        {
            return Err(denied());
        }
        verify_live_mutation(owner, COMMAND, self.epoch)
    }
}

#[derive(Default)]
pub(super) struct Manager {
    slot: Mutex<Option<Arc<Review>>>,
    listing: Mutex<()>,
}
impl Manager {
    pub(super) fn revoke(&self) {
        let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(review) = slot.take() {
            review.cancelled.store(true, Ordering::Release);
        }
    }
    fn offer(&self, epoch: u64) -> Result<Arc<Review>> {
        let mut slot = self.slot.lock().map_err(|_| denied())?;
        if let Some(old) = slot.take() {
            old.cancelled.store(true, Ordering::Release);
        }
        let review = Arc::new(Review {
            id: Uuid::new_v4().to_string(),
            epoch,
            expires_at: now_ms() + LIFETIME,
            until: Instant::now() + Duration::from_millis(LIFETIME as u64),
            claimed: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
        });
        *slot = Some(review.clone());
        Ok(review)
    }
    fn claim(&self, id: &str, epoch: u64) -> Result<Arc<Review>> {
        let slot = self.slot.lock().map_err(|_| denied())?;
        let active = slot
            .as_ref()
            .filter(|s| s.id == id && s.epoch == epoch)
            .ok_or_else(denied)?;
        if active.claimed.swap(true, Ordering::AcqRel) {
            return Err(denied());
        }
        Ok(active.clone())
    }
    fn cancel(&self, id: &str, epoch: u64) {
        let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(active) = slot.take_if(|s| s.id == id && s.epoch == epoch) {
            active.cancelled.store(true, Ordering::Release);
        }
    }
    fn collect(
        &self,
        owner: &OrchestrationService,
        id: &str,
        epoch: u64,
        list: impl FnOnce(&dyn Fn() -> Result<()>) -> Result<Vec<String>>,
    ) -> Result<Value> {
        let _single = self.listing.try_lock().map_err(|_| unavailable())?;
        let approval = self.claim(id, epoch)?;
        let check = || approval.check(owner);
        check()?;
        let distributions = list(&check)?;
        let _gate = owner.authority_guard(COMMAND, epoch)?;
        let mut slot = self.slot.lock().map_err(|_| denied())?;
        check()?;
        if !slot.as_ref().is_some_and(|s| Arc::ptr_eq(s, &approval)) {
            return Err(denied());
        }
        *slot = None;
        Ok(
            json!({"action":ACTION,"generation":owner.generation(),"review":id,"expiresAtMs":approval.expires_at,
            "distributions":distributions}),
        )
    }
}

pub(super) fn finish(
    owner: &OrchestrationService,
    principal: &AuthenticatedPrincipal,
    request: &OrchestrationRequest,
    epoch: u64,
    marker: &Value,
) -> Result<Value> {
    if marker != &json!({"wslInventoryAdmitted":true})
        || request.command != COMMAND
        || !owner.is_primary_writer()
    {
        return Err(denied());
    }
    let command = validate(principal, &request.params, owner.generation())?;
    verify_live_mutation(owner, COMMAND, epoch)?;
    let manager = &owner.wsl_inventory;
    match command {
        Command::Review {} => {
            if !available() {
                return Err(unavailable());
            }
            let _gate = owner.authority_guard(COMMAND, epoch)?;
            let active = manager.offer(epoch)?;
            Ok(
                json!({"action":ACTION,"generation":owner.generation(),"review":active.id,
                "expiresAtMs":active.expires_at,"limit":64}),
            )
        }
        Command::List { review, .. } => manager.collect(owner, &review, epoch, |check| {
            #[cfg(all(windows, target_arch = "x86_64"))]
            {
                native::list(check)
            }
            #[cfg(not(all(windows, target_arch = "x86_64")))]
            {
                check()?;
                Err(unavailable())
            }
        }),
        Command::Cancel { review } => {
            manager.cancel(&review, epoch);
            Ok(
                json!({"action":ACTION,"generation":owner.generation(),"review":review,"cancelled":true}),
            )
        }
    }
}
