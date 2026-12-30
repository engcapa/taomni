//! The normal workspace caller may inspect one approved source file.
//! Selecting its public header needs a disjoint request and decision. A
//! Worker can never submit a path or open this desktop-only endpoint.
use super::*;
use serde::Deserialize;
#[path = "header_set_handoff.rs"]
mod set;
pub(super) use set::SetRequest;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Request {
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
    Inspect {
        recipe: workspace::Recipe,
        relative_path: String,
        header_name: String,
        query: workspace::Query,
    },
    Start {
        review: String,
        manifest_digest: String,
        confirmed: bool,
        public_sources: bool,
    },
    Locations {
        operation_id: String,
    },
}

impl Request {
    pub(super) fn apply(
        self,
        owner: &Arc<OrchestrationService>,
        access: Access,
        approve: impl FnOnce(Access, Resource) -> Result<Value>,
    ) -> Result<Value> {
        let sub = &self.subscription_id;
        if !matches!(access.scope, Scope::Definition | Scope::References)
            || sub.is_empty()
            || sub.len() > 128
            || owner.is_read_only()
        {
            return Err(denied());
        }
        owner.with_owner_subscription(sub, || Ok(()))?;
        let vault = access.vault;
        let mut result = match self.command {
            Command::Inspect {
                recipe,
                relative_path,
                header_name,
                query,
            } => {
                if owner.worker_sessions.find(&access.dispatch)?.is_some() {
                    return Err(denied());
                }
                let input = workspace::Input::capture_header(
                    &access,
                    recipe,
                    relative_path,
                    header_name,
                    query,
                    sub.clone(),
                )?;
                let agent = access.agent.clone();
                let run = access.run.clone();
                let mut preview = approve(access, Resource::Workspace(Box::new(input)))?;
                preview["agentId"] = json!(agent);
                preview["runId"] = json!(run);
                preview
            }
            Command::Start {
                review,
                manifest_digest,
                confirmed,
                public_sources,
            } => {
                let approved = owner.worker_sessions.take_for(
                    &access.dispatch,
                    &access.task,
                    &review,
                    vault,
                    workspace::COMMAND,
                )?;
                approved.access.verify_current(access)?;
                if !confirmed || !public_sources {
                    return Err(denied());
                }
                approved
                    .input()
                    .map_err(|_| denied())?
                    .confirm_pair(sub, &manifest_digest)?;
                let op = Operation::new(approved)?;
                op.start(owner)?;
                let receipt = json!({"status":"started","operationId":op.id,"review":review,
                    "expiresAtMs":op.expires,"manifestDigest":manifest_digest});
                tokio::spawn(op.run());
                receipt
            }
            Command::Locations { operation_id } => {
                let op = owner
                    .worker_sessions
                    .find(&access.dispatch)?
                    .ok_or_else(denied)?;
                if op.id != operation_id
                    || op.approval.resource.header_view() != Some("publicHeader")
                {
                    return Err(denied());
                }
                op.approval.access.verify_current(access)?;
                locations(owner, &op, "publicHeader")?
            }
        };
        let _guard = owner.authority_guard(workspace::COMMAND, vault)?;
        owner.with_owner_subscription(sub, || {
            result["subscriptionId"] = json!(sub);
            Ok(result)
        })
    }
}

// Read-only, non-consuming and available only while the original ready
// operation still exists. No location or symbol is persisted on either path.
fn locations(owner: &OrchestrationService, op: &Operation, view: &str) -> Result<Value> {
    let approval = &op.approval;
    approval.while_current(||{
        let s=owner.store_guard()?;
        approval.verify(owner,&s)?;
        let held=op.data.lock().map_err(|_|denied())?;
        if op.stop.is_cancelled()||now_ms()>=op.expires{return Err(denied());}
        let value=held.as_ref().ok_or_else(denied)?;
        if !matches!(value,Projection::Language(_)){return Err(denied());}
        let checked=approval.resource.response(&op.id,value)?;
        if checked["view"]!=view{return Err(denied());}
        Ok(json!({"status":"locations","operationId":op.id,"expiresAtMs":op.expires,"result":checked}))
    })
}
