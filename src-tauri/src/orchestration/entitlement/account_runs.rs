//! A shared local account is reviewed as a complete set. This evidence
//! only applies to a single project and the same personal lead. It never
//! changes the original wildcard selector or funds a different account.
use crate::orchestration::billing_receipts::entitlement::{
    OrchestrationStore, Result, changed, fingerprint, invalid, token,
};
use crate::orchestration::billing_receipts::{Statement, amount};
use rusqlite::params;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const MAX_RUNS: usize = 16;

pub(super) struct Roster {
    anchor: String,
    rows: BTreeMap<String, Row>,
}

struct Row {
    state: String,
    turns: usize,
    net: u128,
    covered: u128,
}

impl Roster {
    pub(super) fn new(run: &str) -> Self {
        Self {
            anchor: run.to_owned(),
            rows: BTreeMap::new(),
        }
    }

    // The reservation query has already required a matching project, lead,
    // owner and local dispatch. Resolve current membership again against the
    // exact invoice and refuse automation, including a broken legacy binding.
    pub(super) fn record(
        &mut self,
        s: &OrchestrationStore,
        run: &str,
        bill: &Statement,
    ) -> Result<()> {
        let state:String=s.conn.query_row(
            "SELECT r.state FROM runs r
             JOIN runs a ON a.id=?2 AND a.project_id=r.project_id AND a.lead_agent=r.lead_agent
               AND a.coordinator_principal='desktop-human' AND a.state='active'
             JOIN tasks t ON t.run_id=r.id
             JOIN dispatches d ON d.task_id=t.id AND d.agent_id=t.agent_id
             WHERE r.id=?1 AND r.coordinator_principal='desktop-human' AND r.state IN ('active','settled')
               AND d.id=?3 AND d.environment_id='local'
               AND NOT EXISTS(SELECT 1 FROM automation_run_budgets b WHERE b.run_id=r.id)
               AND NOT EXISTS(SELECT 1 FROM tasks root WHERE root.run_id=r.id AND root.parent_task_id IS NULL
                 AND (json_extract(root.spec_json,'$.kind') IN ('cron','webhook')
                      OR json_type(root.spec_json,'$.triggerId') IS NOT NULL))",
            params![run,self.anchor,bill.dispatch_id],|r|r.get(0)
        ).map_err(|_|changed())?;
        self.add(run, bill, state)
    }

    // Only the caller that validated the original owner and dispatch
    // may add its charge. Both scopes use the same exact amount limits.
    pub(super) fn add(&mut self, run: &str, bill: &Statement, state: String) -> Result<()> {
        if !token(run) || (self.rows.len() >= MAX_RUNS && !self.rows.contains_key(run)) {
            return Err(changed());
        }
        let row = self.rows.entry(run.to_owned()).or_insert_with(|| Row {
            state: state.clone(),
            turns: 0,
            net: 0,
            covered: 0,
        });
        if state != row.state {
            return Err(changed());
        }
        let covered = &bill.subscription.as_ref().ok_or_else(invalid)?.covered_nano;
        row.net = row
            .net
            .checked_add(amount(&bill.total_nano)?)
            .ok_or_else(invalid)?;
        row.covered = row
            .covered
            .checked_add(amount(covered)?)
            .ok_or_else(invalid)?;
        row.turns += 1;
        Ok(())
    }

    pub(super) fn complete(self) -> Result<Vec<Value>> {
        if !(2..=MAX_RUNS).contains(&self.rows.len()) || !self.rows.contains_key(&self.anchor) {
            return Err(changed());
        }
        Ok(self
            .rows
            .into_iter()
            .map(|(id, row)| {
                json!({
                    "runId":id,"state":row.state,"turns":row.turns,
                    "netNano":row.net.to_string(),"coveredNano":row.covered.to_string(),
                })
            })
            .collect())
    }
}

// Each decision binds the full signed scan and the original ordered row.
// Only counts and review digests survive in the local accounting receipt.
pub(in super::super) fn bind(
    rows: &mut [Value],
    review: &str,
    choice: &mut Value,
    receipt: &mut Value,
) -> Vec<String> {
    let mut consents = Vec::with_capacity(rows.len());
    let mut reviews = Vec::with_capacity(rows.len());
    for item in rows.iter_mut() {
        let value = hex::encode(fingerprint(&json!([
            "taomni.subscription.run-consent.v1",
            review,
            item
        ])));
        consents.push(json!({"confirmed":true,"runId":item["runId"],"review":value}));
        item["review"] = json!(value);
        reviews.push(value);
    }
    choice["allRuns"] = json!(true);
    choice["runConsents"] = json!(consents);
    receipt["runs"] = json!(rows.len());
    reviews
}
