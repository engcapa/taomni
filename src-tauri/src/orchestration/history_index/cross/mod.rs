//! One owner, one ordered comparison, one release. The only durable write
//! is a minimal approval audit. No cross-run rights are added to the indexes.
use super::*;
use scope::{Member, Projection, Scope, Selection, SourcePlan, SourceSelection};
use std::{
    collections::VecDeque,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

mod scope;
mod watch;

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(super) enum Action {
    Preview {
        selection: Selection,
        query: String,
    },
    Search {
        review: String,
        members: Vec<Member>,
        query: String,
        confirmed: bool,
    },
    Check {
        review: String,
        members: Vec<Member>,
    },
    PreviewSources {
        selection: SourceSelection,
        query: String,
    },
    ApproveSource {
        review: String,
        members: Vec<Member>,
        target: Member,
        challenge: String,
        query: String,
        confirmed: bool,
    },
    CheckSources {
        review: String,
        members: Vec<Member>,
        projection: Vec<Projection>,
    },
    Clear {},
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Caller {
    pub(super) subscription_id: String,
    pub(super) generation: String,
    pub(super) run_id: String,
    pub(super) context: String,
    pub(super) epoch: u64,
}

fn valid_uuid(id: &str) -> bool {
    Uuid::parse_str(id).is_ok_and(|v| v.get_version_num() == 4 && v.to_string() == id)
}

struct Ticket {
    caller: Caller,
    review: String,
    created_ms: i64,
    started: Instant,
    scope: OnceLock<Scope>,
    sources: OnceLock<SourcePlan>,
}

impl Ticket {
    fn new(caller: &Caller) -> Self {
        Self {
            caller: caller.clone(),
            review: Uuid::new_v4().to_string(),
            created_ms: now_ms(),
            started: Instant::now(),
            scope: OnceLock::new(),
            sources: OnceLock::new(),
        }
    }

    fn expires(&self) -> i64 {
        self.created_ms.saturating_add(60_000)
    }

    fn live(&self) -> bool {
        self.in_window(now_ms(), self.started.elapsed())
    }

    fn in_window(&self, wall: i64, age: Duration) -> bool {
        (self.created_ms..self.expires()).contains(&wall) && age < Duration::from_secs(60)
    }

    fn scope(&self) -> Result<&Scope> {
        self.scope.get().ok_or_else(changed)
    }

    fn apply(&self, s: &OrchestrationStore, action: &Action) -> Result<Value> {
        if s.generation() != self.caller.generation || !self.live() {
            return Err(changed());
        }
        if matches!(
            action,
            Action::PreviewSources { .. }
                | Action::ApproveSource { .. }
                | Action::CheckSources { .. }
        ) {
            return self.apply_sources(s, action);
        }
        let results = match action {
            Action::Preview { selection, query } => {
                self.scope
                    .set(Scope::preview(s, self, selection, query)?)
                    .map_err(|_| changed())?;
                Value::Null
            }
            Action::Search {
                members,
                query,
                confirmed: true,
                ..
            } => self.scope()?.search(s, self, members, query)?,
            Action::Check { members, .. } => {
                self.scope()?.check(s, self, members)?;
                Value::Null
            }
            _ => return Err(denied()),
        };
        Ok(json!({
            "generation": self.caller.generation, "runId": self.caller.run_id,
            "context": self.caller.context, "review": self.review, "expiresAtMs": self.expires(),
            "members": self.scope()?.members, "results": results
        }))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Preparing,
    Ready,
    Searching,
    Visible,
}

#[derive(Default)]
struct Slot {
    active: Option<(Arc<Ticket>, Phase)>,
    // A clear can race delivery of the original preview IPC. Tombstones
    // prevent late construction. A replay could never recover the old nonce.
    recent: VecDeque<(String, String)>,
}

impl Slot {
    fn start(&mut self, caller: &Caller, action: &Action) -> Result<Option<Arc<Ticket>>> {
        match action {
            Action::Clear {} | Action::Preview { .. } | Action::PreviewSources { .. } => {
                let key = (caller.subscription_id.clone(), caller.context.clone());
                let known = self.recent.contains(&key);
                if !known {
                    self.recent.push_back(key);
                    if self.recent.len() > 64 {
                        self.recent.pop_front();
                    }
                }
                if matches!(action, Action::Clear {}) {
                    if self
                        .active
                        .as_ref()
                        .is_some_and(|(t, _)| t.caller == *caller)
                    {
                        self.active = None;
                    }
                    return Ok(None);
                }
                if known {
                    return Err(changed());
                }
                let ticket = Arc::new(Ticket::new(caller));
                self.active = Some((ticket.clone(), Phase::Preparing));
                Ok(Some(ticket))
            }
            Action::Search { review, .. }
            | Action::Check { review, .. }
            | Action::ApproveSource { review, .. }
            | Action::CheckSources { review, .. } => {
                let (ticket, phase) = self.active.as_mut().ok_or_else(changed)?;
                if ticket.caller != *caller || &ticket.review != review || !ticket.live() {
                    return Err(changed());
                }
                match (*phase, action) {
                    // Consume before queueing for the writer, even on
                    // denial, a lost receipt or a concurrent second click.
                    (Phase::Ready, Action::Search { .. }) if ticket.scope.get().is_some() => {
                        *phase = Phase::Searching
                    }
                    (Phase::Visible, Action::Check { .. }) if ticket.scope.get().is_some() => {}
                    (Phase::Ready, Action::ApproveSource { challenge, .. })
                        if ticket
                            .sources
                            .get()
                            .is_some_and(|plan| plan.awaits(challenge)) =>
                    {
                        *phase = Phase::Searching
                    }
                    (Phase::Visible, Action::CheckSources { .. })
                        if ticket.sources.get().is_some() => {}
                    _ => return Err(changed()),
                }
                Ok(Some(ticket.clone()))
            }
        }
    }

    fn current(&mut self, ticket: &Arc<Ticket>) -> Result<&mut Phase> {
        self.active
            .as_mut()
            .filter(|(t, _)| Arc::ptr_eq(t, ticket) && t.live())
            .map(|(_, phase)| phase)
            .ok_or_else(changed)
    }
}

#[derive(Default)]
pub(in crate::orchestration) struct Groups(Mutex<Slot>);

impl Groups {
    pub(in crate::orchestration) fn revoke(&self) {
        if let Ok(mut slot) = self.0.lock() {
            slot.active = None;
        }
    }

    pub(in crate::orchestration) fn unsubscribe(&self, id: &str) {
        if let Ok(mut slot) = self.0.lock()
            && slot
                .active
                .as_ref()
                .is_some_and(|(ticket, _)| ticket.caller.subscription_id == id)
        {
            slot.active = None;
        }
    }

    fn invalidate(&self, ticket: &Arc<Ticket>) {
        if let Ok(mut slot) = self.0.lock()
            && slot
                .active
                .as_ref()
                .is_some_and(|(t, _)| Arc::ptr_eq(t, ticket))
        {
            slot.active = None;
        }
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Slot>> {
        self.0.lock().map_err(|_| unavailable())
    }
}

fn transact(owner: &OrchestrationService, ticket: &Arc<Ticket>, action: &Action) -> Result<Value> {
    let caller = &ticket.caller;
    owner.commit_then(
        |s| {
            // Keep the subscription and authority locks out of the query.
            // A clear does not have to wait for this writer transaction.
            {
                let _gate = owner.authority_guard(COMMAND, caller.epoch)?;
                owner.with_owner_subscription(&caller.subscription_id, || {
                    owner.history_groups.lock()?.current(ticket)?;
                    Ok(())
                })?;
            }
            let view = ticket.apply(s, action)?;
            // The guard travels through SQL COMMIT and final publication,
            // and the store stays held through the latter.
            let gate = owner.authority_guard(COMMAND, caller.epoch)?;
            owner.with_owner_subscription(&caller.subscription_id, || {
                owner.history_groups.lock()?.current(ticket)?;
                Ok(())
            })?;
            Ok((gate, view))
        },
        |(_gate, view)| {
            owner.with_owner_subscription(&caller.subscription_id, || {
                let mut slot = owner.history_groups.lock()?;
                let phase = slot.current(ticket)?;
                *phase = match (*phase, action) {
                    (Phase::Preparing, Action::Preview { .. } | Action::PreviewSources { .. }) => {
                        Phase::Ready
                    }
                    (Phase::Searching, Action::ApproveSource { .. }) => {
                        if ticket.sources.get().ok_or_else(changed)?.released() {
                            Phase::Visible
                        } else {
                            Phase::Ready
                        }
                    }
                    (Phase::Visible, Action::CheckSources { .. }) => Phase::Visible,
                    (Phase::Searching, Action::Search { .. })
                    | (Phase::Visible, Action::Check { .. }) => Phase::Visible,
                    _ => return Err(changed()),
                };
                Ok(view)
            })
        },
    )
}

pub(super) async fn execute(
    owner: Arc<OrchestrationService>,
    caller: Caller,
    action: Action,
) -> Result<Value> {
    if caller.generation != owner.generation()
        || !valid_uuid(&caller.context)
        || !terms::eligible_id(&caller.run_id)
    {
        return Err(denied());
    }
    let start = {
        let _guard = owner.authority_guard(COMMAND, caller.epoch)?;
        owner.with_owner_subscription(&caller.subscription_id, || {
            owner.history_groups.lock()?.start(&caller, &action)
        })?
    };
    let Some(ticket) = start else {
        return Ok(json!({"context":caller.context,"cleared":true}));
    };
    let host = owner.clone();
    let current = ticket.clone();
    let result = tokio::task::spawn_blocking(move || transact(&host, &current, &action))
        .await
        .map_err(|_| unavailable())
        .and_then(|v| v)
        .and_then(|view| {
            let _guard = owner.authority_guard(COMMAND, caller.epoch)?;
            owner.with_owner_subscription(&caller.subscription_id, || {
                owner.history_groups.lock()?.current(&ticket)?;
                Ok(view)
            })
        });
    if result.is_err() {
        owner.history_groups.invalidate(&ticket);
    }
    result
}

#[cfg(test)]
pub(super) fn test_preview(
    s: &OrchestrationStore,
    caller: &Caller,
    action: &Action,
) -> Result<Value> {
    Ticket::new(caller).apply(s, action)
}

#[test]
fn r956_expiry_uses_both_monotonic_and_wall_clocks_and_clear_beats_queued_reads() {
    let caller = Caller {
        subscription_id: "sub-test".into(),
        generation: "g".into(),
        run_id: "run-test".into(),
        context: Uuid::new_v4().to_string(),
        epoch: 10,
    };
    let mut future = Ticket::new(&caller);
    future.created_ms += 60_000;
    assert!(!future.live());
    let mut expired = Ticket::new(&caller);
    expired.created_ms -= 60_000;
    assert!(!expired.live());
    let old = Ticket::new(&caller);
    assert!(!old.in_window(old.created_ms, Duration::from_secs(60)));
    assert!(old.in_window(old.expires() - 1, Duration::from_secs(59)));
    let mut slot = Slot::default();
    let ticket = Arc::new(Ticket::new(&caller));
    slot.active = Some((ticket.clone(), Phase::Searching));
    assert!(slot.current(&ticket).is_ok());
    slot.start(&caller, &Action::Clear {}).unwrap();
    assert!(slot.current(&ticket).is_err());
}
