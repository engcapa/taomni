use super::*;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    generation: String,
    task_id: String,
    dispatch_id: Option<String>,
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
    History {},
    List {},
    Review {
        target_ref: String,
        route: route::Choice,
    },
    Start {
        review: String,
        confirmed: bool,
    },
    Cancel {
        operation_id: String,
    },
    Dismiss {
        review: String,
    },
}

impl Request {
    pub(super) fn apply(self, owner: &Arc<OrchestrationService>, vault: u64) -> Result<Value> {
        if self.generation != owner.generation()
            || !owner.is_primary_writer()
            || self.task_id.is_empty()
            || self.task_id.len() > 128
        {
            return Err(denied());
        }
        let dispatch = self.dispatch_id.as_deref().unwrap_or_default();
        let task = &self.task_id;
        let manager = &owner.worker_sessions;
        let access = || {
            let store = owner.store_guard()?;
            Access::load(owner, &store, task, dispatch, vault)
        };
        let mut response = match self.command {
            Command::History {} => {
                let store = owner.store_guard()?;
                json!({"status":"history","items":receipts::history(&store,task)?})
            }
            Command::List {} => {
                let granted = access()?;
                let store = owner.store_guard()?;
                let entries = catalog::configured()?
                    .into_iter()
                    .filter(|target| target.engine == granted.engine)
                    .map(|target| target.preview())
                    .collect::<Vec<_>>();
                json!({"status":"catalog","targets":entries,"route":route::Choice::saved(&store)?})
            }
            Command::Review { target_ref, route } => {
                let access = access()?;
                let source = Source::capture(owner, &target_ref)?;
                if source.target.engine != access.engine {
                    return Err(denied());
                }
                let route = route.resolve(owner)?;
                let expires = access.deadline.min(now_ms().saturating_add(60_000));
                let pending = Arc::new(Review {
                    gate: Mutex::new(()),
                    owner: Arc::downgrade(owner),
                    source,
                    route,
                    access,
                    expires,
                    token: Uuid::new_v4().to_string(),
                });
                pending.check()?;
                let view = json!({"status":"review","review":pending.token,"target":pending.source.target.preview(),
                    "expiresAtMs":expires,"route":pending.route.choice});
                let _guard = owner.authority_guard(COMMAND, vault)?;
                manager.retain_review(pending.clone())?;
                let weak = Arc::downgrade(&pending);
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    if let Some(review) = weak.upgrade()
                        && let Some(owner) = review.owner.upgrade()
                        && let Ok(mut pending) = owner.worker_sessions.reviews.lock()
                    {
                        pending.retain(|_, current| !Arc::ptr_eq(current, &review));
                    }
                });
                view
            }
            Command::Dismiss { review } => {
                manager.take(dispatch, task, &review, vault)?;
                json!({"status":"dismissed","review":review})
            }
            Command::Start {
                review,
                confirmed: true,
            } => {
                let op = Operation::new(manager.take(dispatch, task, &review, vault)?)?;
                op.start(owner)?;
                let view = json!({"status":"started","operationId":op.id,"review":review,"expiresAtMs":op.expires});
                tokio::spawn(op.run());
                view
            }
            Command::Start { .. } => return Err(denied()),
            Command::Cancel { operation_id } => {
                let op = manager.find(dispatch)?.ok_or_else(denied)?;
                if op.id != operation_id
                    || op.approval.access.task != *task
                    || op.approval.access.vault != vault
                {
                    return Err(denied());
                }
                let state = owner.commit_admitted(COMMAND, vault, |s| {
                    let state = if op.data.lock().map_err(|_| denied())?.is_some() {
                        "revoked"
                    } else {
                        "cancelling"
                    };
                    op.cancel();
                    op.transition(s, state)?;
                    Ok(state)
                })?;
                json!({"status":state,"operationId":operation_id})
            }
        };
        let _guard = owner.authority_guard(COMMAND, vault)?;
        response["generation"] = json!(self.generation);
        response["taskId"] = json!(task);
        response["dispatchId"] = json!(self.dispatch_id);
        Ok(response)
    }
}

pub(crate) async fn execute(
    owner: Arc<OrchestrationService>,
    window: &str,
    request: Request,
) -> Result<Value> {
    if window != "main" || !cfg!(target_os = "linux") {
        return Err(denied());
    }
    let epoch = owner.capture_request_epoch(COMMAND)?;
    tokio::task::spawn_blocking(move || request.apply(&owner, epoch))
        .await
        .map_err(|_| unavailable())?
}
