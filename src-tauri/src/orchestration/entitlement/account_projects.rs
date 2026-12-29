//! Independent authorization to review all contributors to one existing
//! wildcard account selector. The narrow same-project scan stays separate.
//! Project aliases and approval digests are scoped to this profile.
use super::{super::period_scan::rotation, account_runs};
use crate::orchestration::billing_admission::proof_key;
use crate::orchestration::billing_receipts::{
    Statement, amount,
    entitlement::{OrchestrationStore, Result, changed, fingerprint, invalid, token},
};
use rusqlite::params;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[path = "project_origin.rs"]
mod origin;

#[derive(Default)]
struct Project {
    id: [u8; 32],
    runs: usize,
    turns: usize,
    net: u128,
    covered: u128,
}

#[derive(Default)]
struct Projects {
    login: Option<String>,
    rotations: Option<rotation::Book>,
    members: BTreeMap<String, origin::Assignment>,
    projects: BTreeMap<String, Project>,
}

impl Projects {
    fn record(
        &mut self,
        s: &OrchestrationStore,
        run: &str,
        bill: &Statement,
    ) -> Result<(String, [u8; 32])> {
        let login = proof_key(&bill.identity)?;
        if !token(run) {
            return Err(changed());
        }
        let first = self.login.get_or_insert(login.clone());
        let (assignment, mut origin, claim) = origin::attest(s, run, bill)?;
        if let Some(rotations) = &mut self.rotations {
            let pin = rotations.add(s, bill, claim)?;
            origin = fingerprint(&json!(["taomni.account-project-login.v1", origin, pin]));
        } else if first.as_str() != login.as_str() {
            return Err(changed());
        }
        let alias = alias(&assignment.project);
        let project = self.projects.entry(alias).or_insert_with(|| Project {
            id: assignment.project,
            ..Project::default()
        });
        if project.id != assignment.project {
            return Err(changed());
        }
        let state = assignment.state.clone();
        if let Some(old) = self.members.get(run) {
            if old != &assignment {
                return Err(changed());
            }
        } else {
            self.members.insert(run.into(), assignment);
            project.runs += 1;
        }
        project.turns += 1;
        let covered = &bill.subscription.as_ref().ok_or_else(invalid)?.covered_nano;
        project.net = project
            .net
            .checked_add(amount(&bill.total_nano)?)
            .ok_or_else(invalid)?;
        project.covered = project
            .covered
            .checked_add(amount(covered)?)
            .ok_or_else(invalid)?;
        Ok((state, origin))
    }

    fn complete(self, runs: &mut [Value]) -> Result<Summary> {
        // Do not substitute a broader authorization where the original
        // same-project, same-lead check is sufficient.
        let mut leads = BTreeSet::new();
        for row in runs.iter_mut() {
            let run = row["runId"].as_str().ok_or_else(changed)?;
            let assignment = self.members.get(run).ok_or_else(changed)?;
            leads.insert(assignment.lead);
            row["leadAgent"] = json!(assignment.lead);
            row["projectAlias"] = json!(alias(&assignment.project));
        }
        if runs.len() != self.members.len() || (self.projects.len() < 2 && leads.len() < 2) {
            return Err(changed());
        }
        let rows = self
            .projects
            .into_iter()
            .map(|(alias, project)| {
                json!({
                    "projectAlias":alias,"runs":project.runs,"turns":project.turns,
                    "netNano":project.net.to_string(),"coveredNano":project.covered.to_string()
                })
            })
            .collect();
        Ok(Summary {
            login: self.login.ok_or_else(changed)?,
            rotations: self.rotations,
            rows,
        })
    }
}

fn alias(id: &[u8; 32]) -> String {
    hex::encode(&id[..8])
}

pub(super) struct Book {
    accounts: account_runs::Roster,
    projects: Option<Projects>,
    generation: String,
}

impl Book {
    pub(super) fn new(
        anchor: &str,
        generation: &str,
        projects: bool,
        rotations: Option<rotation::Book>,
    ) -> Self {
        Self {
            accounts: account_runs::Roster::new(anchor),
            projects: projects.then(|| Projects {
                rotations,
                ..Projects::default()
            }),
            generation: generation.into(),
        }
    }

    pub(super) fn across_projects(&self) -> bool {
        self.projects.is_some()
    }

    pub(super) fn record(
        &mut self,
        s: &OrchestrationStore,
        run: &str,
        bill: &Statement,
    ) -> Result<Option<[u8; 32]>> {
        if self.generation != s.generation() {
            return Err(changed());
        }
        if let Some(projects) = &mut self.projects {
            let (state, origin) = projects.record(s, run, bill)?;
            self.accounts.add(run, bill, state)?;
            Ok(Some(origin))
        } else {
            self.accounts.record(s, run, bill)?;
            Ok(None)
        }
    }
    pub(super) fn complete(self) -> Result<Ledger> {
        let mut rows = self.accounts.complete()?;
        let projects = self
            .projects
            .map(|projects| projects.complete(&mut rows))
            .transpose()?;
        Ok(Ledger { rows, projects })
    }
}

struct Summary {
    rows: Vec<Value>,
    login: String,
    rotations: Option<rotation::Book>,
}

pub(in super::super) struct Ledger {
    rows: Vec<Value>,
    projects: Option<Summary>,
}

impl Ledger {
    pub(in super::super) fn rotations_mut(&mut self) -> Option<&mut rotation::Book> {
        self.projects.as_mut()?.rotations.as_mut()
    }
    pub(in super::super) fn rotations(&self) -> Option<&rotation::Book> {
        self.projects.as_ref()?.rotations.as_ref()
    }

    pub(in super::super) fn login(&self) -> Option<&str> {
        self.projects.as_ref().map(|p| p.login.as_str())
    }

    pub(in super::super) fn proof(&self, turns: &str, reports: &str) -> [u8; 32] {
        if let Some(projects) = &self.projects {
            fingerprint(&json!([
                "taomni.account-project-windows.v1",
                turns,
                reports,
                projects.login,
                projects.rows,
                self.rows
            ]))
        } else {
            fingerprint(&json!([
                "taomni.account-run-windows.v1",
                turns,
                reports,
                self.rows
            ]))
        }
    }

    pub(in super::super) fn bind(
        mut self,
        review: &str,
        choice: &mut Value,
        response: &mut Value,
        audit: &mut Value,
    ) {
        let receipt = &mut response["boundary"]["receipt"];
        let reviews = account_runs::bind(&mut self.rows, review, choice, receipt);
        audit["runReviews"] = json!(reviews);
        if let Some(mut projects) = self.projects {
            let mut decisions = Vec::new();
            let mut reviews = Vec::new();
            for project in &mut projects.rows {
                let digest = hex::encode(fingerprint(&json!([
                    "taomni.subscription.project-consent.v1",
                    review,
                    project
                ])));
                project["review"] = json!(digest);
                reviews.push(digest.clone());
                decisions.push(json!({"projectAlias":project["projectAlias"],"review":digest,"confirmed":true}));
            }
            // Bind the approved lead and its own project to each run,
            // including runs with the same net charge and turn count.
            for (index, row) in self.rows.iter().enumerate() {
                let consent = &mut choice["runConsents"][index];
                consent["projectAlias"] = row["projectAlias"].clone();
                consent["leadAgent"] = row["leadAgent"].clone();
            }
            choice["allProjects"] = json!(true);
            choice["projectConsents"] = json!(decisions);
            receipt["projects"] = json!(projects.rows.len());
            audit["projectReviews"] = json!(reviews);
            response["boundary"]["projects"] = json!(projects.rows);
        }
        response["boundary"]["runs"] = json!(self.rows);
        audit["receipt"] = response["boundary"]["receipt"].clone();
    }
}
