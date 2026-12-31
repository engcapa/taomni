//! TASK-23: an owner may enable exactly one existing, disabled, signed
//! document renderer. Never a domain dispatch, plugin command or worker route.
mod audit;
mod consent;
#[cfg(all(test, feature = "qa-release-trust-gates"))]
mod hosted;
mod session;
#[cfg(test)]
mod tests;

use super::{
    command_authority::verify_live_mutation,
    contract::{ErrorCode, OrchestrationError as Error},
    service::OrchestrationService,
    store::now_ms,
};
use crate::plugin::{
    PluginRegistry,
    owner_activation::{PERMISSION, Proof, Target},
};
use audit::Decision;
pub(super) use consent::Pending;
use consent::{Approval, Ticket};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use session::{Client, Owner};
use std::sync::Arc;
use uuid::Uuid;

const COMMAND: &str = "plugin_owner_activation";
type Result<T> = std::result::Result<T, Error>;

fn denied() -> Error {
    Error::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.moduleActivationUnavailable",
    )
}

fn fresh() -> String {
    Uuid::new_v4().to_string()
}
fn valid_id(s: &str) -> bool {
    Uuid::parse_str(s).is_ok_and(|u| u.get_version_num() == 4 && u.to_string() == s)
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Binding {
    generation: String,
    subscription_id: String,
    operation: String,
    module: Target,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
enum Action {
    Inspect {},
    Review {},
    Cancel {},
    Enable { approval: Approval },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Request {
    binding: Binding,
    command: Action,
}

fn projection(proof: &Proof) -> Value {
    json!({"moduleId":proof.target().id(),"version":proof.target().version(),
        "archiveSha256":proof.archive(),"permission":PERMISSION})
}

impl Client {
    fn response(&self, result: Value) -> Value {
        json!({"binding":self.owner.binding,"result":result})
    }

    fn inspect(&self, review: bool) -> Result<Value> {
        let target = self.owner.binding.module;
        if review {
            self.owned(|p| p.begin(&self.owner))?;
        }
        let outcome = self.inspect_inner(target, review);
        if review && outcome.is_err() {
            let _ = self.owned(|p| {
                p.discard(&self.owner);
                Ok(())
            });
        }
        outcome
    }

    fn inspect_inner(&self, target: Target, review: bool) -> Result<Value> {
        let checked = self
            .registry
            .inspect_owner_activation(target, || self.live());
        self.window.check_document()?;
        let proof = match checked {
            Ok(proof) if review && !proof.enabled() => proof,
            other => {
                return self.owned(|p| {
                    if review {
                        p.end_check(&self.owner)?;
                    }
                    Ok(self.response(match other {
                        Ok(proof) => {
                            json!({"status":if proof.enabled() {"enabled"} else {"disabled"},
                        "package":projection(&proof)})
                        }
                        Err(_) => json!({"status":"unavailable"}),
                    }))
                });
            }
        };
        self.record(Decision::Reviewed, Some(&proof))?;
        self.owned(|p| {
            let ticket = Ticket::new(self.owner.clone(), proof)?;
            let response = self.response(ticket.view());
            p.publish(ticket)?;
            Ok(response)
        })
    }

    fn cancel(&self) -> Result<Value> {
        // A tombstone may precede an outstanding verifier. Once approval
        // commits this cannot be reported as cancellation of the write.
        self.owned(|p| {
            p.withdraw(&self.owner);
            Ok(())
        })?;
        self.record(Decision::Cancelled, None)?;
        self.owned(|p| {
            p.discard(&self.owner);
            Ok(self.response(json!({"status":"cancelled"})))
        })
    }

    fn enable(&self, approval: Approval) -> Result<Value> {
        let ticket = self.owned(|p| p.claim(&self.owner, &approval))?;
        let result = self.enable_claimed(&ticket);
        let _ = self.owned(|p| {
            p.discard(&self.owner);
            Ok(())
        });
        result
    }

    fn enable_claimed(&self, ticket: &Ticket) -> Result<Value> {
        self.record(Decision::Approved, Some(&ticket.proof))?;
        self.window.check_document()?;
        let mut attempted = false;
        let changed = self.registry.enable_owner_activation(
            &ticket.proof,
            || ticket.live() && self.live(),
            || self.window.check_document().is_ok(),
            |publication| {
                // Only the prepared atomic transition is authorized here.
                // Neither the verifier nor a SQLite transaction runs inside it.
                let result = self.owned(|pending| {
                    pending.submitting(&self.owner, ticket)?;
                    self.window.publish(self.owner.renderer, || {
                        attempted = true;
                        publication.commit().map_err(|_| denied())
                    })
                });
                result.map_err(|_| crate::plugin::owner_activation::denied())
            },
        );
        if attempted {
            self.window.invalidate(self.owner.binding.module);
        }
        let checked = changed.and_then(|_| {
            self.registry
                .inspect_owner_activation(self.owner.binding.module, || self.live())
        });
        let fresh = match checked {
            Ok(proof) if ticket.proof.observed_enabled(&proof) => proof,
            _ => {
                // Approval is never reusable, even if the state rename was
                // durable and the subsequent verification failed.
                let _ = self.record(Decision::Unconfirmed, Some(&ticket.proof));
                return Err(denied());
            }
        };
        self.record(Decision::Observed, Some(&fresh))?;
        self.window.check_document()?;
        self.owned(
            |_| Ok(self.response(json!({"status":"activated","package":projection(&fresh)}))),
        )
    }

    fn run(&self, command: Action) -> Result<Value> {
        self.window.check_document()?;
        self.owned(|_| Ok(()))?;
        match command {
            Action::Inspect {} => self.inspect(false),
            Action::Review {} => self.inspect(true),
            Action::Cancel {} => self.cancel(),
            Action::Enable { approval } => self.enable(approval),
        }
    }
}

pub(crate) struct Call(Client, Action);

impl Call {
    pub(crate) fn execute(self, vault: &crate::vault::Vault) -> Result<Value> {
        if !vault
            .status()
            .is_ok_and(|s| s.state == crate::vault::VaultStateKind::Unlocked)
        {
            return Err(denied());
        }
        self.0.run(self.1)
    }
}

// Capture the original epoch and renderer before scheduling any blocking
// work. Waiting for a worker can never lend a request a later unlock.
pub(crate) fn capture(
    service: Arc<OrchestrationService>,
    registry: Arc<PluginRegistry>,
    window: tauri::WebviewWindow,
    request: Request,
) -> Result<Call> {
    use tauri::Manager as _;
    if window.label() != "main"
        || !window
            .url()
            .is_ok_and(|u| session::local_shell(&u, tauri::is_dev(), cfg!(windows)))
    {
        return Err(denied());
    }
    let app = window.app_handle().clone();
    let renderer = crate::webview_recovery::output_generation(&app, "main").ok_or_else(denied)?;
    let owner = Owner::capture(&service, window.label(), renderer, request.binding)?;
    Ok(Call(
        Client {
            service,
            registry,
            window: session::Window::Main(app),
            owner,
        },
        request.command,
    ))
}
