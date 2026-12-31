//! An explicitly bound account budget can span more than one issuer
//! period. Each operation must match its original run selector exactly.
use super::{Intent, Operation, Result, Subject, invalid};
use crate::orchestration::{billing_receipts::Statement, budget_store::build_budget_scope_key};
use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AccountMode {
    Unbound,
    SingleRun,
    AllRuns,
    AllProjects,
    ProjectRotations,
    SharedCycles,
    IdleWindows { shared: bool },
}

pub(in super::super) fn selection<'a>(
    scope: &'a str,
    run: &str,
) -> Result<(&'a str, &'a str, i64)> {
    policy(scope, run, run)
}

fn policy<'a>(scope: &'a str, run: &str, selector: &str) -> Result<(&'a str, &'a str, i64)> {
    let (name, provider) = super::super::account(scope, run)?;
    let original = scope
        .rsplit_once("|reset:")
        .and_then(|(_, n)| n.parse::<i64>().ok())
        .filter(|n| *n > 0)
        .ok_or_else(invalid)?;
    if scope != build_budget_scope_key(name, provider, "local", selector, Some(original)) {
        return Err(invalid());
    }
    Ok((name, provider, original))
}

impl Intent {
    // Each wider selector requires its own affirmative scope. Unsupported
    // clients and unrecognized variants never fall back to a narrow review.
    pub(super) fn local(
        operation: &Operation,
        target: &Subject,
        scope: &str,
        renewal: &str,
    ) -> Result<Self> {
        let account_mode = match operation {
            Operation::BeginLocal { .. } => AccountMode::Unbound,
            Operation::BeginAccount { .. } => AccountMode::SingleRun,
            Operation::BeginAccountRuns { .. } => AccountMode::AllRuns,
            Operation::BeginAccountProjects {
                all_projects: true, ..
            } => AccountMode::AllProjects,
            Operation::BeginAccountProjectRotations {
                all_projects: true,
                all_rotations: true,
                ..
            } if cfg!(target_os = "linux") => AccountMode::ProjectRotations,
            Operation::BeginAccountIdleWindows {
                all_projects: true,
                all_rotations: true,
                include_idle_windows: true,
                include_shared_cycles,
                ..
            } if cfg!(target_os = "linux") => AccountMode::IdleWindows {
                shared: *include_shared_cycles,
            },
            Operation::BeginAccountSharedCycles {
                all_projects: true,
                all_rotations: true,
                include_shared_cycles: true,
                ..
            } if cfg!(target_os = "linux") => AccountMode::SharedCycles,
            _ => return Err(invalid()),
        };
        let intent = Self {
            account_mode,
            separate: false,
            subject: target.clone(),
            scope: scope.into(),
            renewal: renewal.into(),
        };
        if intent.account() {
            intent.account_policy()?;
        }
        Ok(intent)
    }

    pub(super) fn account(&self) -> bool {
        self.account_mode != AccountMode::Unbound
    }
    pub(super) fn shared(&self) -> bool {
        self.account_mode == AccountMode::AllRuns || self.projects()
    }
    pub(super) fn projects(&self) -> bool {
        self.account_mode == AccountMode::AllProjects || self.rotations()
    }

    pub(super) fn rotations(&self) -> bool {
        self.account_mode == AccountMode::ProjectRotations
            || self.shared_cycles()
            || self.idle_windows()
    }

    pub(super) fn idle_windows(&self) -> bool {
        matches!(self.account_mode, AccountMode::IdleWindows { .. })
    }

    pub(super) fn shared_cycles(&self) -> bool {
        matches!(
            self.account_mode,
            AccountMode::SharedCycles | AccountMode::IdleWindows { shared: true }
        )
    }

    pub(super) fn account_policy(&self) -> Result<(&str, &str, i64)> {
        let Subject::Run { run_id } = &self.subject else {
            return Err(invalid());
        };
        if self.separate || !self.account() {
            return Err(invalid());
        }
        if self.shared() {
            policy(&self.scope, run_id, "*")
        } else {
            selection(&self.scope, run_id)
        }
    }

    pub(super) fn covers(&self, bill: &Statement) -> Result<bool> {
        if !self.account() {
            return Ok(true);
        }
        let (account, provider, _) = self.account_policy()?;
        Ok(bill.identity.account == account && bill.identity.provider == provider)
    }

    pub(super) fn inherited(&self, params: &Value) -> bool {
        if self.account() {
            self.account_policy().is_ok()
                && params["inheritComposite"] == true
                && params["subscriptionBoundary"]["accountScope"] == true
                && (if self.shared_cycles() {
                    params["subscriptionBoundary"]["includeSharedCycles"] == true
                        && params["subscriptionBoundary"]["cycleConsents"].is_array()
                } else {
                    params["subscriptionBoundary"]
                        .get("includeSharedCycles")
                        .is_none()
                        && params["subscriptionBoundary"]
                            .get("cycleConsents")
                            .is_none()
                })
                && (if self.idle_windows() {
                    params["subscriptionBoundary"]["includeIdleWindows"] == true
                } else {
                    params["subscriptionBoundary"]
                        .get("includeIdleWindows")
                        .is_none()
                })
                && (if self.rotations() {
                    params["subscriptionBoundary"]["allRotations"] == true
                        && params["subscriptionBoundary"]["rotationConsents"].is_array()
                } else {
                    params["subscriptionBoundary"].get("allRotations").is_none()
                        && params["subscriptionBoundary"]
                            .get("rotationConsents")
                            .is_none()
                })
                && (if self.projects() {
                    params["subscriptionBoundary"]["allProjects"] == true
                        && params["subscriptionBoundary"]["projectConsents"].is_array()
                } else {
                    params["subscriptionBoundary"].get("allProjects").is_none()
                        && params["subscriptionBoundary"]
                            .get("projectConsents")
                            .is_none()
                })
                && (if self.shared() {
                    params["subscriptionBoundary"]["allRuns"] == true
                } else {
                    params["subscriptionBoundary"].get("allRuns").is_none()
                })
        } else {
            params.get("inheritComposite").is_none()
                && params["subscriptionBoundary"].get("accountScope").is_none()
        }
    }
}
