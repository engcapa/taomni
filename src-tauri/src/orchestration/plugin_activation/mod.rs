//! The main owner may enable a signed renderer. Disabling an unused
//! renderer requires a separate purpose, consent and exclusive startup.
mod purpose;
use purpose::Intent;
mod audit;
mod consent;
#[cfg(all(test, feature = "qa-release-trust-gates"))]
mod deactivation_hosted;
#[cfg(test)]
mod deactivation_tests;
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
    owner_activation::{Eligibility, PERMISSION, Proof, Publication, Target},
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
    ReviewDisable {},
    CancelDisable {},
    Disable { approval: consent::DisableApproval },
    ReviewDisableEditor {},
    CancelDisableEditor {},
    DisableEditor { approval: consent::DisableApproval },
    ReviewDisablePdf {},
    CancelDisablePdf {},
    DisablePdf { approval: consent::DisableApproval },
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
            Ok(proof) if review && self.owner.intent.before() == proof.enabled() => proof,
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
        if self.owner.intent != Intent::Enable {
            let status = match self.registry.disable_eligibility(target) {
                Eligibility::Available => None,
                Eligibility::ExclusiveRequired => Some("exclusiveRequired"),
                Eligibility::AlreadyUsed => Some("alreadyUsed"),
                Eligibility::Busy => Some("busy"),
            };
            if let Some(status) = status {
                return self.owned(|p| {
                    p.end_check(&self.owner)?;
                    Ok(self.response(json!({"status":status})))
                });
            }
        }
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
            Ok(self.response(json!({"status": self.owner.intent.cancelled()})))
        })
    }

    fn submit(&self, approval: Approval) -> Result<Value> {
        let ticket = self.owned(|p| p.claim(&self.owner, &approval))?;
        let result = self.apply_claimed(&ticket);
        let _ = self.owned(|p| {
            p.discard(&self.owner);
            Ok(())
        });
        result
    }

    fn apply_claimed(&self, ticket: &Ticket) -> Result<Value> {
        self.record(Decision::Approved, Some(&ticket.proof))?;
        self.window.check_document()?;
        let mut attempted = false;
        let mut published = false;
        let live = || ticket.live() && self.live();
        let original = || self.window.check_document().is_ok();
        let publish = |publication: Publication<'_>| {
            let result = self.owned(|pending| {
                pending.submitting(&self.owner, ticket)?;
                self.window.publish(self.owner.renderer, || {
                    attempted = true;
                    let record = publication.commit().map_err(|_| denied())?;
                    published = true;
                    Ok(record)
                })
            });
            result.map_err(|_| crate::plugin::owner_activation::denied())
        };
        let changed = match self.owner.intent {
            Intent::Enable => {
                self.registry
                    .enable_owner_activation(&ticket.proof, live, original, publish)
            }
            Intent::DisableImage | Intent::DisableEditor | Intent::DisablePdf => self
                .registry
                .disable_owner_renderer(&ticket.proof, live, original, publish),
        };
        // Lifecycle locking is over. Drain only after publication, including
        // when the subsequent identity check could not confirm the outcome.
        let drained = self.owner.intent == Intent::Enable
            || !published
            || self
                .service
                .on_plugin_disable_or_upgrade(self.owner.binding.module.slug(), now_ms())
                .is_ok_and(|report| {
                    report.data_preserved && report.plugin_slug == self.owner.binding.module.slug()
                });
        if attempted {
            self.window.invalidate(self.owner.binding.module);
        }
        let checked = changed.and_then(|_| {
            if !drained || !published {
                return Err(crate::plugin::owner_activation::denied());
            }
            self.registry
                .inspect_owner_activation(self.owner.binding.module, || self.live())
        });
        let fresh = match checked {
            Ok(proof) if self.owner.intent.observed(&ticket.proof, &proof) => proof,
            _ => {
                // Approval is never reusable, even if the state rename was
                // durable and the subsequent verification failed.
                let _ = self.record(Decision::Unconfirmed, Some(&ticket.proof));
                return Err(denied());
            }
        };
        self.record(Decision::Observed, Some(&fresh))?;
        self.window.check_document()?;
        self.owned(|_| {
            Ok(self.response(
                json!({"status":self.owner.intent.observed_status(),"package":projection(&fresh)}),
            ))
        })
    }

    fn run(&self, command: Action) -> Result<Value> {
        if self.owner.intent != command.intent()
            || !self.owner.intent.supports(self.owner.binding.module)
        {
            return Err(denied());
        }
        self.window.check_document()?;
        self.owned(|_| Ok(()))?;
        match command {
            Action::Inspect {} => self.inspect(false),
            Action::Review {}
            | Action::ReviewDisable {}
            | Action::ReviewDisableEditor {}
            | Action::ReviewDisablePdf {} => self.inspect(true),
            Action::Cancel {}
            | Action::CancelDisable {}
            | Action::CancelDisableEditor {}
            | Action::CancelDisablePdf {} => self.cancel(),
            Action::Enable { approval } => self.submit(approval),
            Action::Disable { approval }
            | Action::DisableEditor { approval }
            | Action::DisablePdf { approval } => self.submit(approval.into_approval()),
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
    let mut owner = Owner::capture(&service, window.label(), renderer, request.binding)?;
    owner.intent = request.command.intent();
    if !owner.intent.supports(owner.binding.module) {
        return Err(denied());
    }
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
