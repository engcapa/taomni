//! A different provider or issuer may supply dates for its own account.
//! Require the actual local Run lineage and the historical login witness.
//! Never inspect current credentials or include raw issuer and account IDs.
use super::{OrchestrationStore, Result, Selection, fingerprint, invalid, trigger_evidence};
use crate::orchestration::{
    billing_admission, billing_receipts::Statement, scheduler::MAX_PARENT_DEPTH,
};
use rusqlite::params;
use serde_json::{Value, json};

// A direct Run can have tasks assigned to different agents. Bind the entire
// task path to that Run. Occurrences covered by an independent trigger go
// through Registration::verify, which checks its root and the fired event.
pub(super) fn run_proof(
    s: &OrchestrationStore,
    run: &str,
    bill: &Statement,
) -> Result<Option<[u8; 32]>> {
    let key = billing_admission::proof_key(&bill.identity)?;
    let Some(login) = trigger_evidence::login_evidence(s, bill, &key)? else {
        return Ok(None);
    };
    let mut stmt = s
        .conn
        .prepare(
            "WITH RECURSIVE path(id,parent,depth,agent) AS (
           SELECT t.id,t.parent_task_id,t.depth,t.agent_id FROM tasks t
           JOIN dispatches d ON d.task_id=t.id AND d.agent_id=t.agent_id
           WHERE d.id=?1 AND t.run_id=?2 AND t.depth BETWEEN 0 AND ?3
           UNION ALL
           SELECT p.id,p.parent_task_id,p.depth,p.agent_id FROM path child
           JOIN tasks p ON p.id=child.parent AND p.run_id=?2
           WHERE child.depth>0 AND p.depth=child.depth-1)
         SELECT id,parent,depth,agent FROM path ORDER BY depth",
        )
        .map_err(|_| invalid())?;
    let path = stmt
        .query_map(params![bill.dispatch_id, run, MAX_PARENT_DEPTH], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
            ))
        })
        .map_err(|_| invalid())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|_| invalid())?;
    if !matches!(path.first(), Some((_, None, 0, _))) {
        return Ok(None);
    }
    Ok(Some(fingerprint(&json!([
        "taomni.subscription.funded-run.v1",
        run,
        path,
        login
    ]))))
}

// A complete, ordered list of dates is echoed at confirmation, with an explicit
// true for each row. Every per-account review binds the entire lease and
// ledger digest, so equal dates on another ticket provide no consent.
pub(super) fn project(
    selection: &Selection,
    response: &mut Value,
    choice: &mut Value,
    audit: &mut Value,
) -> Result<()> {
    let first = selection.primary()?;
    let mut rows = Vec::with_capacity(selection.accounts.len());
    let mut consents = Vec::with_capacity(selection.accounts.len());
    let mut reviews = Vec::with_capacity(selection.accounts.len());
    for account in &selection.accounts {
        let before = &account.previous;
        let current = &account.current;
        let identity = &current.identity;
        let issuer = hex::encode(fingerprint(&json!([
            "taomni.subscription.issuer-alias.v1",
            current.profile_generation,
            identity.provider,
            identity.issuer
        ])));
        let mut row = json!({
            "provider":identity.provider, "issuerAlias":&issuer[..16],
            "accountAlias":identity.account_alias(&current.profile_generation),
            "currency":current.currency, "planId":current.plan_id, "turns":account.turns,
            "previousRevision":before.revision.to_string(), "revision":current.revision.to_string(),
            "previousStartMs":before.cycle_start_ms,"startMs":current.cycle_start_ms,
            "endMs":current.cycle_end_ms
        });
        let review = hex::encode(fingerprint(&json!([
            "taomni.subscription.source-consent.v1",
            selection.digest,
            row
        ])));
        row["review"] = json!(review);
        // Signed snapshots are informative only. The budget command carries
        // no entitlement amounts, conversion rates or inferred limit.
        let mut visible = row.clone();
        visible["reported"] = json!({
            "previousObservedAtMs":before.observed_at_ms, "previousRemainingNano":before.remaining_nano,
            "observedAtMs":current.observed_at_ms, "remainingNano":current.remaining_nano
        });
        rows.push(visible);
        row["confirmed"] = json!(true);
        consents.push(row);
        reviews.push(review);
    }
    let mut view = json!({"review":selection.digest, "sources":rows,
        "previousStartMs":first.previous.cycle_start_ms,"startMs":first.current.cycle_start_ms,
        "endMs":first.current.cycle_end_ms});
    if let Some(coverage) = selection.coverage {
        view["coverage"] = json!(coverage);
    }
    response["boundary"] = view;
    choice["sourceConsents"] = json!(consents);
    audit["sourceReviews"] = json!(reviews);
    Ok(())
}
