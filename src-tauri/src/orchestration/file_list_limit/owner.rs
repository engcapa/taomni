//! Main-window-only controls for an existing live listing permission.
//! An in-memory review contains no path, names or transferable lease.
use super::*;
use serde::{Deserialize, Serialize};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    generation: String,
    subscription_id: String,
    run_id: String,
    task_id: String,
    dispatch_id: String,
    revision: String,
    directory_scope: Command,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
enum Command {
    Status {},
    Review {
        receipt: String,
        choice: Choice,
    },
    Apply {
        receipt: String,
        choice: Choice,
        review: String,
        confirmed: bool,
    },
    Dismiss {
        review: String,
    },
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
enum Choice {
    Restrict {
        path: String,
        cursor: String,
        entries: Vec<Entry>,
    },
    Withdraw {},
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    kind: String,
}

impl Choice {
    fn name(&self) -> &'static str {
        match self {
            Self::Restrict { .. } => "restrict",
            Self::Withdraw {} => "withdraw",
        }
    }

    fn scope(&self) -> Result<(&str, Option<usize>)> {
        match self {
            Self::Withdraw {} => Ok((".", None)),
            Self::Restrict {
                path,
                cursor,
                entries,
            } if valid(cursor)
                && entries.len() <= 32
                && entries.iter().all(|row| {
                    !row.name.is_empty()
                        && row.name.len() <= 255
                        && matches!(row.kind.as_str(), "directory" | "regular-file")
                }) =>
            {
                Ok((path, Some(entries.len())))
            }
            _ => Err(denied()),
        }
    }

    fn inventory(
        &self,
        state: &Access,
        generation: &str,
        vault: u64,
        actor: &AuthenticatedPrincipal,
        stamp: &Stamp,
    ) -> Result<Option<Restriction>> {
        let Self::Restrict {
            path,
            cursor,
            entries,
        } = self
        else {
            return Ok(None);
        };
        let listing = listing::Observation {
            generation,
            target: &state.target,
            grant: &state.grant,
            lineage: &state.lineage,
            vault_epoch: vault,
            caller: actor,
            policy: &state.policy,
        }
        .capture(path, 0)?;
        let page = listing.view;
        if page["nextOffset"] != Value::Null
            || page["review"] != *cursor
            || page["entries"] != json!(entries)
        {
            return Err(denied());
        }
        let op = &stamp.op;
        Ok(Some(Restriction {
            path: digest(json!(["path", op, path])),
            entries: entries.len(),
            snapshot: digest(json!(["snapshot", op, listing.revision])),
            lease: stamp.lease.clone().ok_or_else(denied)?,
        }))
    }
}

#[derive(PartialEq, Eq)]
struct Stamp {
    op: String,
    authorization: String,
    lease: Option<String>,
    deadline: i64,
}

struct Pending {
    token: String,
    owner: String,
    decision: String,
    deadline: i64,
    until: Instant,
}

impl Pending {
    fn current(&self, now: i64) -> bool {
        self.deadline > now
            && self.deadline.saturating_sub(now) <= 60_000
            && self.until > Instant::now()
    }
}

#[derive(Default)]
pub(crate) struct Manager(Mutex<Option<Pending>>);

impl Manager {
    pub(in crate::orchestration) fn revoke(&self) {
        if let Ok(mut pending) = self.0.lock() {
            *pending = None;
        }
    }
    fn publish(&self, fresh: Pending) -> Result<()> {
        *self.0.lock().map_err(|_| denied())? = Some(fresh);
        Ok(())
    }
    fn take(&self, owner: &str, token: &str) -> Result<Pending> {
        let mut guard = self.0.lock().map_err(|_| denied())?;
        if guard
            .as_ref()
            .is_none_or(|p| p.owner != owner || p.token != token)
        {
            return Err(denied());
        }
        guard.take().ok_or_else(denied)
    }
}

impl Request {
    fn identity(&self) -> Value {
        json!({"generation":self.generation,"subscriptionId":self.subscription_id,
            "runId":self.run_id,"taskId":self.task_id,"dispatchId":self.dispatch_id,"revision":self.revision})
    }
    fn actor(&self) -> AuthenticatedPrincipal {
        AuthenticatedPrincipal::desktop_human("main", now_ms())
    }
    fn access(&self, s: &OrchestrationStore, vault: u64) -> Result<Access> {
        if s.generation() != self.generation {
            return Err(denied());
        }
        let args = json!({"action":LIST,"runId":self.run_id,"taskId":self.task_id,"dispatchId":self.dispatch_id});
        let access = Access::load(s, &self.actor(), &args, vault, now_ms())?;
        let version: i64 = s
            .conn
            .query_row(
                "SELECT revision FROM tasks WHERE id=?1 AND run_id=?2",
                params![self.task_id, self.run_id],
                |r| r.get(0),
            )
            .map_err(|_| denied())?;
        if version.to_string() != self.revision {
            return Err(denied());
        }
        Ok(access)
    }

    fn status(
        &self,
        owner: &OrchestrationService,
        s: &OrchestrationStore,
        vault: u64,
    ) -> Result<Value> {
        let a = self.access(s, vault)?;
        let can_restrict = a.policy.state() == "plan"
            && live_worker(owner, &self.actor(), &a.target, now_ms()).is_ok();
        let mut data = self.identity();
        data["phase"] = json!("status");
        data["mode"] = json!(a.policy.state());
        data["receipt"] = json!(a.policy.receipt);
        data["recordedAtMs"] = json!(a.policy.recorded());
        data["entries"] = json!(a.policy.restriction().map(|(_, r)| r.entries));
        data["canRestrict"] = json!(can_restrict);
        Ok(data)
    }

    fn stamp(
        &self,
        owner: &OrchestrationService,
        s: &OrchestrationStore,
        vault: u64,
        request: &Decision,
        state: &Access,
    ) -> Result<Stamp> {
        let (path, count) = request.choice.scope()?;
        if !valid(request.receipt)
            || request.receipt != state.policy.receipt
            || state.policy.withdrawn()
            || !listing::acceptable(path, vault)
        {
            return Err(denied());
        }
        let now = now_ms();
        let mut deadline = state.grant.expires_at_ms;
        let target = &state.target;
        let op = digest(json!(["directory.change.v1", request.token]));
        unix::authorize(s, target, &state.grant, path, vault, now)?;
        let lease = if count.is_some() {
            if state.policy.state() != "plan" {
                return Err(denied());
            }
            let live = live_worker(owner, &self.actor(), target, now)?;
            deadline = deadline.min(live.expires);
            Some(digest(json!(["worker", op, live.digest])))
        } else {
            None
        };
        if deadline <= now {
            return Err(denied());
        }
        Ok(Stamp {
            authorization: state.authority(&op, vault),
            op,
            lease,
            deadline,
        })
    }

    fn verify(
        &self,
        owner: &OrchestrationService,
        s: &OrchestrationStore,
        vault: u64,
        request: &Decision,
        expected: &Stamp,
    ) -> Result<Access> {
        let a = self.access(s, vault)?;
        if &self.stamp(owner, s, vault, request, &a)? != expected {
            return Err(denied());
        }
        Ok(a)
    }
}

struct Decision<'a> {
    receipt: &'a str,
    choice: &'a Choice,
    token: &'a str,
}

impl Decision<'_> {
    fn proof(&self, bound: &str, stamp: &Stamp, scope: &Option<Restriction>) -> String {
        digest(json!([
            bound,
            self.receipt,
            self.token,
            self.choice,
            stamp.op,
            stamp.authorization,
            stamp.lease,
            stamp.deadline,
            scope
        ]))
    }
    fn fields(&self, request: &Request) -> Result<Value> {
        let mut data = request.identity();
        data["review"] = json!(self.token);
        data["action"] = json!(self.choice.name());
        data["entries"] = json!(self.choice.scope()?.1);
        data["previous"] = json!(self.receipt);
        Ok(data)
    }
}

fn prepare(
    owner: &OrchestrationService,
    r: &Request,
    vault: u64,
    decision: &Decision,
) -> Result<(Stamp, Option<Restriction>)> {
    let (access, stamp) = {
        let store = owner.store_guard()?;
        let _gate = owner.authority_guard(COMMAND, vault)?;
        owner.with_owner_subscription(&r.subscription_id, || {
            let access = r.access(&store, vault)?;
            let stamp = r.stamp(owner, &store, vault, decision, &access)?;
            Ok((access, stamp))
        })?
    };
    // This is the only owner-side filesystem work. There is no writer,
    // authority or subscription lock while reading names. Every future
    // read must independently check the sealed inventory again.
    let inventory = decision
        .choice
        .inventory(&access, &r.generation, vault, &r.actor(), &stamp)?;
    Ok((stamp, inventory))
}

fn review(
    owner: &OrchestrationService,
    r: &Request,
    vault: u64,
    authority: &str,
    request: Decision,
) -> Result<Value> {
    let (stamp, exact) = prepare(owner, r, vault, &request)?;
    let s = owner.store_guard()?;
    let _gate = owner.authority_guard(COMMAND, vault)?;
    owner.with_owner_subscription(&r.subscription_id, || {
        r.verify(owner, &s, vault, &request, &stamp)?;
        let now = now_ms();
        let deadline = stamp.deadline.min(now.saturating_add(60_000));
        if deadline <= now {
            return Err(denied());
        }
        let pending = Pending {
            token: request.token.to_owned(),
            owner: authority.to_string(),
            decision: request.proof(authority, &stamp, &exact),
            deadline,
            until: Instant::now() + Duration::from_millis((deadline - now) as u64),
        };
        let mut data = request.fields(r)?;
        data["phase"] = json!("review");
        data["expiresAtMs"] = json!(deadline);
        owner.worker_sessions.directory_limits.publish(pending)?;
        Ok(data)
    })
}

fn apply(
    owner: &OrchestrationService,
    r: &Request,
    vault: u64,
    authority: &str,
    request: Decision,
) -> Result<Value> {
    // Take only this exact review. Concurrent or repeated decisions and
    // requests arriving after a dismissal cannot acquire the same ticket.
    let pending = owner
        .worker_sessions
        .directory_limits
        .take(authority, request.token)?;
    if !pending.current(now_ms()) {
        return Err(denied());
    }
    let (stamp, exact) = prepare(owner, r, vault, &request)?;
    if request.proof(authority, &stamp, &exact) != pending.decision {
        return Err(denied());
    }
    owner.commit_then(
        |s| {
            let gate = owner.authority_guard(COMMAND, vault)?;
            let data = owner.with_owner_subscription(&r.subscription_id, || {
                let access = r.verify(owner, s, vault, &request, &stamp)?;
                let at = now_ms();
                if !pending.current(at) {
                    return Err(denied());
                }
                let changed = access.policy.submit(
                    s,
                    &access.target,
                    &stamp.op,
                    &stamp.authorization,
                    exact,
                    at,
                )?;
                let after = r.access(s, vault)?;
                if after.policy != changed
                    || after.authority(&stamp.op, vault) != stamp.authorization
                    || !pending.current(now_ms())
                {
                    return Err(denied());
                }
                if let Some(expected) = &stamp.lease {
                    let current = live_worker(owner, &r.actor(), &after.target, now_ms())?;
                    if &digest(json!(["worker", stamp.op, current.digest])) != expected {
                        return Err(denied());
                    }
                }
                let mut data = request.fields(r)?;
                data["phase"] = json!("committed");
                data["receipt"] = json!(changed.receipt);
                data["recordedAtMs"] = json!(changed.recorded());
                Ok(data)
            })?;
            Ok((gate, data))
        },
        |(_gate, data)| owner.with_owner_subscription(&r.subscription_id, || Ok(data)),
    )
}

fn handle(owner: &OrchestrationService, r: &Request, vault: u64) -> Result<Value> {
    let identity = digest(json!([r.identity(), owner.instance_id(), vault]));
    match &r.directory_scope {
        Command::Status {} => {
            let s = owner.store_guard()?;
            let _gate = owner.authority_guard(COMMAND, vault)?;
            owner.with_owner_subscription(&r.subscription_id, || r.status(owner, &s, vault))
        }
        Command::Review { receipt, choice } => {
            let token = digest(json!([Uuid::new_v4().to_string(), identity]));
            review(
                owner,
                r,
                vault,
                &identity,
                Decision {
                    receipt,
                    choice,
                    token: &token,
                },
            )
        }
        Command::Apply {
            receipt,
            choice,
            review,
            confirmed: true,
        } if valid(review) => apply(
            owner,
            r,
            vault,
            &identity,
            Decision {
                receipt,
                choice,
                token: review,
            },
        ),
        Command::Dismiss { review } if valid(review) => {
            let _gate = owner.authority_guard(COMMAND, vault)?;
            owner.with_owner_subscription(&r.subscription_id, || {
                owner
                    .worker_sessions
                    .directory_limits
                    .take(&identity, review)?;
                let mut result = r.identity();
                result["phase"] = json!("dismissed");
                result["review"] = json!(review);
                Ok(result)
            })
        }
        _ => Err(denied()),
    }
}

pub(crate) async fn execute(
    owner: Arc<OrchestrationService>,
    label: &str,
    request: Request,
) -> Result<Value> {
    if label != "main"
        || owner.is_read_only()
        || !owner.is_primary_writer()
        || request.generation != owner.generation()
        || request.revision.len() > 20
        || [
            &request.run_id,
            &request.task_id,
            &request.dispatch_id,
            &request.subscription_id,
        ]
        .iter()
        .any(|s| s.is_empty() || s.len() > 256)
    {
        return Err(denied());
    }
    let vault = owner.capture_request_epoch(COMMAND)?;
    let subscription = request.subscription_id.clone();
    let host = owner.clone();
    let value = tokio::task::spawn_blocking(move || handle(&host, &request, vault))
        .await
        .map_err(|_| denied())??;
    let _gate = owner.authority_guard(COMMAND, vault)?;
    owner.with_owner_subscription(&subscription, || Ok(value))
}

#[cfg(test)]
impl Manager {
    pub(in crate::orchestration::file_stat) fn expire(&self, wall: bool) {
        let mut handle = self.0.lock().unwrap();
        let slot = handle.as_mut().unwrap();
        if wall {
            slot.deadline = now_ms();
        } else {
            slot.until = Instant::now();
        }
    }
}
