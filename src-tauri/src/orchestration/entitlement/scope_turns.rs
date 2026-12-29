//! A mismatched row must remain in the reservation page. A missing
//! owner or unusable login fails the entire review. Only an explicit
//! all-projects ledger accepts a candidate outside the anchor project.
//! The exact membership of each such row is checked after authentication.
use super::{OrchestrationStore, Origin, Result, Turn, invalid, params};

pub(super) fn turns(
    s: &OrchestrationStore,
    scope: &str,
    reset: i64,
    origin: &Origin,
    after: Option<&(String, String)>,
    limit: usize,
    projects: bool,
) -> Result<Vec<Turn>> {
    let mut statement=s.conn.prepare(
        "SELECT r.dispatch_id,r.turn_id,d.agent_id,x.id,b.trigger_id,p.envelope,p.revision,p.received_at_ms,
          CASE WHEN b.trigger_id IS NOT NULL THEN json_array(b.scope_key,b.estimated_nano,b.turn_mode,a.id,a.kind,
             a.owner,a.project_id,a.timezone,a.schedule,a.config_json,a.enabled,a.updated_at_ms) END
         FROM budget_reservations r
         LEFT JOIN dispatches d ON d.id=r.dispatch_id AND d.environment_id='local'
         LEFT JOIN tasks t ON t.id=d.task_id AND d.agent_id=t.agent_id
         LEFT JOIN runs x ON x.id=t.run_id AND x.coordinator_principal='desktop-human'
          AND (?8 OR (x.project_id=?3 AND x.lead_agent=?4))
         LEFT JOIN automation_run_budgets b ON b.run_id=x.id AND b.scope_key=r.scope_key
         LEFT JOIN automation_triggers a ON a.id=b.trigger_id
         LEFT JOIN billing_turn_statements p ON p.dispatch_id=r.dispatch_id AND p.reservation_turn_id=r.turn_id
           AND p.revision=(SELECT max(q.revision) FROM billing_turn_statements q
            WHERE q.dispatch_id=r.dispatch_id AND q.reservation_turn_id=r.turn_id)
         WHERE r.scope_key=?1 AND r.reset_at_ms=?2 AND r.dispatch_id!='__policy__'
           AND (?6 IS NULL OR (r.dispatch_id,r.turn_id)>(?6,?7))
         ORDER BY r.dispatch_id,r.turn_id LIMIT ?5"
    ).map_err(|_|invalid())?;
    statement
        .query_map(
            params![
                scope,
                reset,
                origin.project,
                origin.lead,
                limit as i64,
                after.map(|v| v.0.as_str()),
                after.map(|v| v.1.as_str()),
                projects
            ],
            |r| {
                Ok(Turn {
                    dispatch: r.get(0)?,
                    turn: r.get(1)?,
                    agent: r.get(2)?,
                    run: r.get(3)?,
                    trigger: r.get(4)?,
                    envelope: r.get(5)?,
                    revision: r.get(6)?,
                    received: r.get(7)?,
                    schedule: r.get(8)?,
                })
            },
        )
        .map_err(|_| invalid())?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|_| invalid())
}
