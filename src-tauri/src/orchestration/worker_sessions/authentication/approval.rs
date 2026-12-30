use super::*;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Request {
    generation: String,
    subscription_id: String,
    task_id: String,
    dispatch_id: String,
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
    ReviewAuthentication {
        operation_id: String,
    },
    AuthorizeAuthentication {
        operation_id: String,
        consent: Consent,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Consent {
    view: String,
    round_id: String,
    target_ref: String,
    expires_at_ms: i64,
    confirmed: bool,
}

pub(crate) async fn execute(
    owner: Arc<OrchestrationService>,
    window: &str,
    registry: Arc<PluginRegistry>,
    profile: PathBuf,
    request: Request,
) -> Result<Value> {
    if window != "main" {
        return Err(denied());
    }
    let epoch = owner.capture_request_epoch(REMOTE)?;
    tokio::task::spawn_blocking(move || request.apply(&owner, epoch, registry, profile))
        .await
        .map_err(|_| denied())?
}

impl Request {
    pub(in crate::orchestration::worker_sessions) fn apply(
        self,
        owner: &Arc<OrchestrationService>,
        epoch: u64,
        registry: Arc<PluginRegistry>,
        profile: PathBuf,
    ) -> Result<Value> {
        let (operation, consent) = match self.command {
            Command::ReviewAuthentication { operation_id } => (operation_id, None),
            Command::AuthorizeAuthentication {
                operation_id,
                consent,
            } => (operation_id, Some(consent)),
        };
        let op = owner
            .worker_sessions
            .find(&self.dispatch_id)?
            .ok_or_else(denied)?;
        let a = &op.approval.access;
        if self.generation != owner.generation()
            || self.generation != a.generation
            || self.task_id != a.task
            || self.dispatch_id != a.dispatch
            || epoch != a.vault
            || operation != op.id
            || !owner.is_primary_writer()
        {
            return Err(denied());
        }
        owner.with_owner_subscription(&self.subscription_id, || Ok(()))?;
        let mut result = match consent {
            None => preview(&op, &self.subscription_id)?,
            Some(input) => authorize(&op, &self.subscription_id, input, registry, profile)?,
        };
        let _guard = owner.authority_guard(REMOTE, epoch)?;
        owner.with_owner_subscription(&self.subscription_id, || Ok(()))?;
        result["subscriptionId"] = json!(self.subscription_id);
        result["generation"] = json!(a.generation);
        result["taskId"] = json!(a.task);
        result["dispatchId"] = json!(a.dispatch);
        Ok(result)
    }
}

fn preview(op: &Operation, subscription: &str) -> Result<Value> {
    transact(op, |s| {
        receipts::phase(op, s, PENDING, None)?;
        let mut slot = op.authentication.0.lock().map_err(|_| denied())?;
        let State::Waiting {
            round,
            view,
            sender,
        } = &mut *slot
        else {
            return Err(denied());
        };
        if sender.is_closed() || !round.current(now_ms()) {
            return Err(denied());
        }
        let original = target(op)?;
        let remote = op.approval.remote().map_err(|_| denied())?;
        let ticket = Uuid::new_v4();
        *view = Some((ticket, subscription.to_owned()));
        Ok(json!({
            "status":"authenticationReview","operationId":op.id,"target":original.preview(),
            "route":remote.route.choice,"agentId":op.approval.access.agent,
            "roundId":round.id,"view":ticket.to_string(),"expiresAtMs":round.expires,
            "method":"keyboard-interactive","moduleVersion":crate::plugin::agent_mfa::VERSION
        }))
    })
}

fn authorize(
    op: &Operation,
    subscription: &str,
    input: Consent,
    registry: Arc<PluginRegistry>,
    profile: PathBuf,
) -> Result<Value> {
    let (sender, proof) = transact(op, |s| {
        receipts::phase(op, s, PENDING, None)?;
        let mut slot = op.authentication.0.lock().map_err(|_| denied())?;
        let State::Waiting {
            round,
            view: Some((view, original)),
            sender,
        } = &*slot
        else {
            return Err(denied());
        };
        let at = now_ms();
        if !round.current(at)
            || sender.is_closed()
            || !input.confirmed
            || original.as_str() != subscription
            || input.round_id != round.id
            || input.expires_at_ms != round.expires
            || input.view != view.to_string()
            || input.target_ref != op.approval.resource.digest()
        {
            return Err(denied());
        }
        let access = &op.approval.access;
        let context = access.authentication_context(&input.target_ref, &op.approval.token);
        let digest = hex::encode(Sha256::digest(
            json!([
                POLICY,
                op.id,
                context,
                subscription,
                input.view,
                round.id,
                round.created,
                round.expires,
                at,
                op.approval.remote().map_err(|_| denied())?.route.choice,
            ])
            .to_string(),
        ));
        let proof = Arc::new(Proof {
            round: round.clone(),
            subscription: subscription.to_owned(),
            at,
            digest,
        });
        op.approval
            .owner
            .upgrade()
            .ok_or_else(denied)?
            .with_owner_subscription(subscription, || receipts::submit(op, s, &proof))?;
        let State::Waiting { sender, .. } = std::mem::replace(&mut *slot, State::Closed) else {
            return Err(denied());
        };
        *slot = State::Submitted(proof.clone());
        Ok((sender, proof))
    })?;
    // No request can reach the host before commit, even if a trigger or
    // transaction failure happened after the original row was updated.
    current(op, &proof)?;
    sender
        .send(Approved {
            proof,
            registry,
            profile,
        })
        .map_err(|_| denied())?;
    Ok(
        json!({"status":SUBMITTING,"operationId":op.id,"view":input.view,
        "roundId":input.round_id,"expiresAtMs":input.expires_at_ms,"targetRef":input.target_ref}),
    )
}
