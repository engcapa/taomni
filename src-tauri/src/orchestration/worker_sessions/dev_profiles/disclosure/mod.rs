//! A separate owner decision can disclose one eligible display name to
//! one active Worker. No list of saved session IDs, addresses, credentials
//! or connection capability is ever sent to that Worker.
use super::*;
use crate::orchestration::worker_sessions::{
    Access, Failure, Operation, PUBLIC_PROFILE, Projection, Resource, Review, Scope, receipts,
};
use tokio_util::sync::CancellationToken;

mod input;
pub(in crate::orchestration::worker_sessions) use input::Input;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Request {
    context: String,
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
    List {
        after: Option<String>,
    },
    Review {
        profile_operation_id: String,
    },
    Check {
        review: String,
    },
    Start {
        review: String,
        profile_operation_id: String,
        confirmed: bool,
        public_name_only: bool,
        preview_digest: String,
    },
    Dismiss {
        review: Option<String>,
    },
    History {},
    Cancel {
        operation_id: String,
    },
}

pub(super) fn eligible(entry: &Entry) -> bool {
    // The personal editor may keep a port as the name. It cannot be
    // disclosed as a substitute for the deliberately omitted endpoint.
    let lower = entry.label.to_ascii_lowercase();
    !entry.label.contains(&entry.port.to_string())
        && ![
            "github_pat_",
            "ghp_",
            "sk-ant-",
            "sk-proj-",
            "xoxb-",
            "lease-",
            "bearer eyj",
        ]
        .iter()
        .any(|part| lower.contains(*part))
}

fn subject(review: &Review) -> Result<&Input> {
    match &review.resource {
        Resource::PublicProfile(input) => Ok(input),
        _ => Err(denied()),
    }
}

impl Request {
    fn live(&self, ctx: &Owner<'_>) -> Result<Access> {
        let dispatch = self.dispatch_id.as_deref().ok_or_else(denied)?;
        let store = ctx.service.store_guard()?;
        let access = Access::load(ctx.service, &store, &self.task_id, dispatch, ctx.vault)?;
        if access.scope != Scope::PublicProfile {
            return Err(denied());
        }
        Ok(access)
    }

    fn pending(
        &self,
        ctx: &Owner<'_>,
        slot: &Slot,
        ticket: &str,
        take: bool,
    ) -> Result<Arc<Review>> {
        let mut guard = slot.public_name.lock().map_err(|_| denied())?;
        let review = guard.as_ref().ok_or_else(denied)?;
        if !subject(review)?.same(ctx, self, ticket) {
            return Err(denied());
        }
        if take {
            guard.take().ok_or_else(denied)
        } else {
            Ok(review.clone())
        }
    }

    fn dismiss(&self, ctx: &Owner<'_>, slot: &Slot, ticket: Option<&str>) -> Result<Value> {
        let mut guard = slot.public_name.lock().map_err(|_| denied())?;
        if let Some(row) = guard.as_ref() {
            if subject(row)?.same(ctx, self, ticket.unwrap_or(&row.token)) {
                guard.take();
            } else if ticket.is_some() {
                return Err(denied());
            }
        }
        Ok(json!({"status":"dismissed","review":ticket}))
    }

    fn preview(&self, ctx: &Owner<'_>, slot: &Slot, id: &str) -> Result<Value> {
        if !uuid(id)
            || ctx
                .service
                .worker_sessions
                .find(self.dispatch_id.as_deref().ok_or_else(denied)?)?
                .is_some()
        {
            return Err(denied());
        }
        let access = self.live(ctx)?;
        self.dismiss(ctx, slot, None)?;
        let input = Input::capture(ctx, access, self.context.clone(), id)?;
        let answer = input.preview(ctx)?;
        let approval = input.review(ctx);
        approval.check()?;
        let token = approval.token.clone();
        ctx.publish(|| {
            *slot.public_name.lock().map_err(|_| denied())? = Some(approval);
            Ok(())
        })?;
        let weak = Arc::downgrade(ctx.service);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(TTL as u64)).await;
            if let Some(owner) = weak.upgrade()
                && let Ok(mut pending) = owner.worker_sessions.dev_profiles.public_name.lock()
                && pending.as_ref().is_some_and(|r| r.token == token)
            {
                *pending = None;
            }
        });
        Ok(answer)
    }

    fn history(&self, ctx: &Owner<'_>) -> Result<Value> {
        let s = ctx.service.store_guard()?;
        let bound:bool=s.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks t JOIN settings p ON p.key='worker.session.plan.v1.' || t.id
             WHERE t.id=?1 AND t.role='worker' AND t.parent_task_id IS NULL
               AND json_extract(p.value_json,'$.generation')=?2
               AND json_extract(p.value_json,'$.run')=t.run_id
               AND json_extract(p.value_json,'$.agent')=t.agent_id
               AND json_extract(p.value_json,'$.action')=?3)",
            rusqlite::params![self.task_id,ctx.service.generation(),PUBLIC_PROFILE],|r|r.get(0)
        ).map_err(|_|denied())?;
        if !bound {
            return Err(denied());
        }
        Ok(
            json!({"status":"history","items":receipts::matching_history(&s,&self.task_id,[PUBLIC_PROFILE])?}),
        )
    }

    fn cancel(&self, ctx: &Owner<'_>, id: &str) -> Result<Value> {
        let dispatch = self.dispatch_id.as_deref().ok_or_else(denied)?;
        let op = ctx
            .service
            .worker_sessions
            .find(dispatch)?
            .ok_or_else(denied)?;
        let a = &op.approval.access;
        if !uuid(id)
            || op.id != id
            || a.scope != Scope::PublicProfile
            || a.vault != ctx.vault
            || a.generation != ctx.service.generation()
            || a.dispatch != dispatch
            || a.task != self.task_id
        {
            return Err(denied());
        }
        // Withdrawal stays possible even if the source has since changed.
        let state = ctx.service.commit_admitted(COMMAND, ctx.vault, |s| {
            ctx.service.with_owner_subscription(ctx.subscription, || {
                let state = if op.data.lock().map_err(|_| denied())?.is_some() {
                    "revoked"
                } else {
                    "cancelling"
                };
                op.cancel();
                op.transition(s, state)?;
                Ok(state)
            })
        })?;
        Ok(json!({"status":state,"operationId":op.id}))
    }

    pub(super) fn execute(&self, ctx: &Owner<'_>, slot: &Slot) -> Result<Value> {
        if !uuid(&self.context)
            || self.task_id.is_empty()
            || self.task_id.len() > 128
            || self
                .dispatch_id
                .as_deref()
                .is_some_and(|v| v.is_empty() || v.len() > 128)
        {
            return Err(denied());
        }
        let mut response = match &self.command {
            Command::List { after } => {
                let access = self.live(ctx)?;
                self.dismiss(ctx, slot, None)?;
                let db = Database::read_only(ctx)?;
                let result = ledger::candidates(ctx, &db, after.as_deref())?;
                access.verify_current(self.live(ctx)?)?;
                db.current(ctx)?;
                result
            }
            Command::Review {
                profile_operation_id,
            } => self.preview(ctx, slot, profile_operation_id)?,
            Command::Check { review } => {
                let approval = self.pending(ctx, slot, review, false)?;
                approval.check()?;
                subject(&approval)?.preview(ctx)?
            }
            Command::Start {
                review,
                profile_operation_id,
                confirmed,
                public_name_only,
                preview_digest,
            } => {
                let approval = self.pending(ctx, slot, review, true)?;
                if !*confirmed || !*public_name_only {
                    return Err(denied());
                }
                subject(&approval)?.approve(ctx, profile_operation_id, preview_digest)?;
                let op = Operation::new(approval)?;
                op.start(ctx.service)?;
                let result = json!({"status":"started","operationId":op.id,"review":review,"expiresAtMs":op.expires});
                tokio::spawn(op.run());
                result
            }
            Command::Dismiss { review } => self.dismiss(ctx, slot, review.as_deref())?,
            Command::History {} => self.history(ctx)?,
            Command::Cancel { operation_id } => self.cancel(ctx, operation_id)?,
        };
        response["context"] = json!(self.context);
        response["taskId"] = json!(self.task_id);
        response["dispatchId"] = json!(self.dispatch_id);
        Ok(response)
    }
}

pub(in crate::orchestration::worker_sessions) async fn read(
    review: Arc<Review>,
    stop: CancellationToken,
) -> std::result::Result<Projection, Failure> {
    tokio::task::spawn_blocking(move || {
        if stop.is_cancelled() {
            return Err(Failure::Cancelled);
        }
        review.check().map_err(|_| Failure::Revoked)?;
        let value = subject(&review)
            .and_then(|input| input.read(&review.token))
            .map_err(|_| Failure::Revoked)?;
        if stop.is_cancelled() {
            return Err(Failure::Cancelled);
        }
        Ok(value)
    })
    .await
    .map_err(|_| Failure::Revoked)?
}
