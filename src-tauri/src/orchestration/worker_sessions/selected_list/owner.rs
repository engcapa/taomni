//! Main-window selection precedes the first directory or source read.
//! Review, explicit start, dismissal and revocation have disjoint fields.
use super::*;
use crate::orchestration::worker_sessions::receipts;
use std::{sync::Mutex, time::Duration};

#[path = "graph_owner.rs"]
mod graph;
pub(in crate::orchestration::worker_sessions) use graph::GraphRequest;

#[derive(Deserialize)]
#[serde(transparent)]
pub(in crate::orchestration::worker_sessions) struct Request(Envelope<Step>);

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Envelope<S> {
    subscription_id: String,
    run_id: String,
    revision: String,
    step: S,
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Step {
    Inspect {
        folder: Folder,
        inspect_names: bool,
    },
    Start {
        review: String,
        digest: String,
        folder: Folder,
        names: Vec<String>,
        public_names: bool,
        share_once: bool,
    },
    Dismiss {
        review: String,
    },
    Cancel {
        operation_id: String,
    },
    History {},
}

struct Owner<'a> {
    service: &'a Arc<OrchestrationService>,
    vault: u64,
    subscription: &'a str,
    task: &'a str,
    scope: Scope,
    dispatch: &'a str,
    run: &'a str,
    revision: &'a str,
}

impl Request {
    pub(in crate::orchestration::worker_sessions) fn apply(
        self,
        service: &Arc<OrchestrationService>,
        endpoint: &str,
        task: &str,
        dispatch: &str,
        vault: u64,
    ) -> Result<Value> {
        self.0.call(service, endpoint, task, dispatch, vault)
    }
}

trait Decision {
    const SCOPE: Scope;
    fn execute(self, owner: &Owner<'_>) -> Result<Value>;
}

impl Decision for Step {
    const SCOPE: Scope = Scope::SelectedList;
    fn execute(self, owner: &Owner<'_>) -> Result<Value> {
        Ok(match self {
            Step::History {} => owner.history()?,
            Step::Inspect {
                folder,
                inspect_names: true,
            } => owner.inspect(folder)?,
            Step::Dismiss { review } => {
                owner.take(&review)?;
                json!({"status":"dismissed","review":review})
            }
            Step::Start {
                review,
                digest,
                folder,
                names,
                public_names: true,
                share_once: true,
            } => owner.start(review, digest, folder, names)?,
            Step::Cancel { operation_id } => owner.cancel(operation_id)?,
            _ => return Err(denied()),
        })
    }
}

impl<S: Decision> Envelope<S> {
    fn call(
        self,
        service: &Arc<OrchestrationService>,
        endpoint: &str,
        task: &str,
        dispatch: &str,
        vault: u64,
    ) -> Result<Value> {
        if endpoint != workspace::COMMAND
            || service.is_read_only()
            || self.subscription_id.is_empty()
            || self.subscription_id.len() > 128
            || self.run_id.is_empty()
            || self.run_id.len() > 128
            || dispatch.len() > 128
            || self.revision.len() > 19
            || !self
                .revision
                .parse::<i64>()
                .is_ok_and(|v| v > 0 && v.to_string() == self.revision)
        {
            return Err(denied());
        }
        let owner = Owner {
            service,
            scope: S::SCOPE,
            vault,
            subscription: &self.subscription_id,
            task,
            dispatch,
            run: &self.run_id,
            revision: &self.revision,
        };
        service.with_owner_subscription(owner.subscription, || Ok(()))?;
        let mut result = self.step.execute(&owner)?;
        result["runId"] = json!(self.run_id);
        result["revision"] = json!(self.revision);
        result["subscriptionId"] = json!(self.subscription_id);
        let _guard = service.authority_guard(workspace::COMMAND, vault)?;
        service.with_owner_subscription(&self.subscription_id, || Ok(result))
    }
}

impl Owner<'_> {
    fn matches(&self, approval: &Review) -> Result<()> {
        let access = &approval.access;
        if access.scope != self.scope
            || access.task != self.task
            || access.run != self.run
            || access.revision.to_string() != self.revision
            || access.dispatch != self.dispatch
            || access.vault != self.vault
            || approval.selected()?.subscriber() != self.subscription
        {
            return Err(denied());
        }
        Ok(())
    }

    fn load(&self) -> Result<(Access, String)> {
        let service = self.service;
        let manager = &service.worker_sessions;
        if self.dispatch.is_empty()
            || manager.find(self.dispatch)?.is_some()
            || (self.scope == Scope::IncludeGraph
                && manager
                    .reviews
                    .lock()
                    .map_err(|_| denied())?
                    .get(self.dispatch)
                    .is_some_and(|review| review.expires > now_ms()))
        {
            return Err(denied());
        }
        let (access, stamp) = {
            let store = service.store_guard()?;
            let access = Access::load(service, &store, self.task, self.dispatch, self.vault)?;
            if access.scope != self.scope
                || access.run != self.run
                || access.revision.to_string() != self.revision
            {
                return Err(denied());
            }
            let stamp = registration(&store, &access)?;
            (access, stamp)
        };
        Ok((access, stamp))
    }

    fn inspect(&self, folder: Folder) -> Result<Value> {
        let (access, stamp) = self.load()?;
        let expires = access.deadline.min(now_ms().saturating_add(60_000));
        // All filesystem observations happen outside the store transaction.
        let input = Input::capture(&access, self.subscription.into(), stamp, folder, expires)?;
        self.publish(access, input)
    }

    fn publish(&self, access: Access, input: Input) -> Result<Value> {
        let expires = input.window.expires;
        let service = self.service;
        let manager = &service.worker_sessions;
        let review = Arc::new(Review {
            gate: Mutex::new(()),
            owner: Arc::downgrade(service),
            access,
            resource: Resource::WorktreeSelection(Box::new(input)),
            token: Uuid::new_v4().to_string(),
            expires,
        });
        review.check()?;
        let input = review.selected()?;
        let mut view = json!({"status":"review","review":review.token,"expiresAtMs":expires,"digest":input.digest,
            "agentId":review.access.agent});
        match &input.snapshot {
            Snapshot::Directory { folder, image, .. } => {
                view["folder"] = json!(folder);
                view["names"] = json!(image.names);
            }
            Snapshot::Graph(index) => {
                self.record_graph_read(&review, index)?;
                view["graph"] = index.view();
            }
        }
        let _guard = service.authority_guard(workspace::COMMAND, self.vault)?;
        service.with_owner_subscription(self.subscription, || {
            if manager.find(self.dispatch)?.is_some() {
                return Err(denied());
            }
            manager.store_review(review.clone(), self.scope == Scope::SelectedList)
        })?;
        let weak = Arc::downgrade(&review);
        let delay = Duration::from_millis(expires.saturating_sub(now_ms()).max(0) as u64);
        tokio::spawn(async move {
            tokio::time::sleep(delay).await;
            if let Some(old) = weak.upgrade()
                && let Some(service) = old.owner.upgrade()
                && let Ok(mut pending) = service.worker_sessions.reviews.lock()
            {
                pending.retain(|_, current| !Arc::ptr_eq(&old, current));
            }
        });
        Ok(view)
    }

    fn take(&self, token: &str) -> Result<Arc<Review>> {
        let mut reviews = self
            .service
            .worker_sessions
            .reviews
            .lock()
            .map_err(|_| denied())?;
        let existing = reviews.get(self.dispatch).ok_or_else(denied)?;
        self.matches(existing)?;
        if existing.token != token || existing.expires <= now_ms() {
            return Err(denied());
        }
        reviews.remove(self.dispatch).ok_or_else(denied)
    }

    fn start(
        &self,
        token: String,
        digest: String,
        folder: Folder,
        names: Vec<String>,
    ) -> Result<Value> {
        let review = self.take(&token)?;
        let input = review.selected()?;
        if input.digest != digest
            || !matches!(&input.snapshot, Snapshot::Directory{folder:f,image,..} if *f==folder && image.names==names)
        {
            return Err(denied());
        }
        self.activate(review, token, digest)
    }

    fn activate(&self, review: Arc<Review>, token: String, digest: String) -> Result<Value> {
        let input = review.selected()?;
        input.accepted.set(()).map_err(|_| denied())?;
        let operation = Operation::new(review)?;
        // Reopen the exact approved inventory before committing the
        // receipt. Never return the old review to the pool after failure.
        operation.start(self.service)?;
        let response = json!({"status":"started","review":token,"operationId":operation.id,
            "digest":digest,"expiresAtMs":operation.expires});
        tokio::spawn(operation.run());
        Ok(response)
    }

    fn cancel(&self, operation_id: String) -> Result<Value> {
        let manager = &self.service.worker_sessions;
        let op = manager.find(self.dispatch)?.ok_or_else(denied)?;
        self.matches(&op.approval)?;
        if operation_id != op.id {
            return Err(denied());
        }
        // A disappearing directory must not prevent an owner from
        // withdrawing the undelivered result. No filesystem read is needed.
        let status = self
            .service
            .commit_admitted(workspace::COMMAND, self.vault, |s| {
                self.service.with_owner_subscription(self.subscription, || {
                    let ready = op.data.lock().map_err(|_| denied())?.is_some();
                    op.verify_bound_receipt(s, ready)?;
                    let next = if ready { "revoked" } else { "cancelling" };
                    op.cancel();
                    op.transition(s, next)?;
                    Ok(next)
                })
            })?;
        if status == "revoked" {
            manager.release(&op);
        }
        Ok(json!({"status":status,"operationId":operation_id}))
    }

    fn history(&self) -> Result<Value> {
        let store = self.service.store_guard()?;
        let valid:bool=store.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks t JOIN runs r ON r.id=t.run_id
             WHERE r.id=?1 AND t.id=?2 AND CAST(t.revision AS TEXT)=?3
               AND r.coordinator_principal='desktop-human' AND t.agent_id=r.lead_agent
               AND (?4='' OR t.active_dispatch_id=?4)
               AND t.role='worker' AND t.parent_task_id IS NULL
               AND json_extract(t.spec_json,'$.approvedBy')='desktop-human'
               AND json_array_length(t.requested_scope_json)=2
               AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value=?5)
               AND EXISTS(SELECT 1 FROM json_each(t.requested_scope_json) WHERE value='worktree:read'))",
            params![self.run,self.task,self.revision,self.dispatch,self.scope.action()],|r|r.get(0)
        ).map_err(|_|denied())?;
        if !valid {
            return Err(denied());
        }
        let rows = receipts::matching_history(&store, self.task, [self.scope.action()])?;
        Ok(json!({"status":"history","items":rows}))
    }
}
