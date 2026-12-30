//! The desktop chooses a closed include tree and confirms every file.
//! The worker can only claim an ordinal projection by its operation ID.
use super::*;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in super::super) struct SetRequest {
    subscription_id: String,
    command: SetCommand,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Checked {
    ordinal: u8,
    parent: u8,
    sha256: String,
    bytes: u64,
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum SetCommand {
    Inspect {
        recipe: workspace::Recipe,
        relative_path: String,
        header_names: Vec<String>,
        query: workspace::Query,
    },
    Start {
        review: String,
        manifest_digest: String,
        reviewed_headers: Vec<Checked>,
        confirmed: bool,
        public_sources: bool,
    },
    Locations {
        operation_id: String,
    },
}

impl SetRequest {
    pub(in super::super) fn apply(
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
            SetCommand::Inspect {
                recipe,
                relative_path,
                header_names,
                query,
            } => {
                if owner.worker_sessions.find(&access.dispatch)?.is_some() {
                    return Err(denied());
                }
                let input = workspace::Input::capture_headers(
                    &access,
                    recipe,
                    relative_path,
                    header_names,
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
            SetCommand::Start {
                review,
                manifest_digest,
                reviewed_headers,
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
                if !confirmed || !public_sources || !(2..=8).contains(&reviewed_headers.len()) {
                    return Err(denied());
                }
                let checked = reviewed_headers
                    .iter()
                    .map(|entry| {
                        (
                            usize::from(entry.ordinal),
                            usize::from(entry.parent),
                            entry.bytes,
                            entry.sha256.as_str(),
                        )
                    })
                    .collect::<Vec<_>>();
                approved.input().map_err(|_| denied())?.confirm_headers(
                    sub,
                    &manifest_digest,
                    &checked,
                )?;
                let op = Operation::new(approved)?;
                op.start(owner)?;
                let receipt = json!({"status":"started","operationId":op.id,"review":review,
                    "expiresAtMs":op.expires,"manifestDigest":manifest_digest,"view":"publicHeaders"});
                tokio::spawn(op.run());
                receipt
            }
            SetCommand::Locations { operation_id } => {
                let op = owner
                    .worker_sessions
                    .find(&access.dispatch)?
                    .ok_or_else(denied)?;
                if op.id != operation_id
                    || !op.approval.input().map_err(|_| denied())?.group_owner(sub)
                {
                    return Err(denied());
                }
                op.approval.access.verify_current(access)?;
                locations(owner, &op, "publicHeaders")?
            }
        };
        let _guard = owner.authority_guard(workspace::COMMAND, vault)?;
        owner.with_owner_subscription(sub, || {
            result["subscriptionId"] = json!(sub);
            Ok(result)
        })
    }
}
