//! A Run or its own cron budget has no permanent account selector. Discover
//! the closing period only from authenticated invoices for every reserved
//! turn. Never infer an account from a task label or a new login.
use super::{Balance, OrchestrationStore, Result, invalid, pair, params};
use crate::orchestration::{
    billing_identity::authenticate, billing_receipts::Statement,
    supervisor_actors::resolve_provider_model,
};
use rusqlite::OptionalExtension;
use sha2::{Digest, Sha256};

const MAX_TURNS: usize = 128;

pub(super) struct Evidence {
    pub previous: Balance,
    pub current: Balance,
    pub digest: String,
}

struct Origin {
    lead: String,
    project: String,
    trigger: Option<String>,
    binding: String,
}

fn origin(s: &OrchestrationStore, run: &str, scope: &str) -> Result<Origin> {
    if !super::token(run) {
        return Err(invalid());
    }
    let (lead,project):(String,String)=s.conn.query_row(
        "SELECT lead_agent,project_id FROM runs WHERE id=?1 AND state='active' AND coordinator_principal='desktop-human'",
        [run],|r|Ok((r.get(0)?,r.get(1)?))).map_err(|_|invalid())?;
    if scope == format!("run:{run}") {
        return Ok(Origin {
            lead,
            project,
            trigger: None,
            binding: String::new(),
        });
    }
    let trigger = format!("cron-{run}");
    if scope != format!("trigger:{trigger}") {
        return Err(invalid());
    }
    let binding=s.conn.query_row(
        "SELECT json_array(id,kind,project_id,timezone,schedule,config_json,enabled,updated_at_ms)
          FROM automation_triggers WHERE id=?1 AND owner='desktop-human' AND kind='cron' AND project_id=?2
           AND json_extract(config_json,'$.leadAgent')=?3
           AND (json_type(config_json,'$.budgetScopeKey') IS NULL OR json_extract(config_json,'$.budgetScopeKey')=?4)",
        params![trigger,project,lead,scope],|r|r.get(0)).map_err(|_|invalid())?;
    Ok(Origin {
        lead,
        project,
        trigger: Some(trigger),
        binding,
    })
}

struct Turn {
    dispatch: String,
    turn: String,
    agent: Option<String>,
    run: Option<String>,
    trigger: Option<String>,
    envelope: Option<String>,
    revision: Option<i64>,
    received: Option<i64>,
    schedule: Option<String>,
}

fn turns(s: &OrchestrationStore, scope: &str, reset: i64, origin: &Origin) -> Result<Vec<Turn>> {
    let mut statement=s.conn.prepare(
        "SELECT r.dispatch_id,r.turn_id,d.agent_id,x.id,b.trigger_id,p.envelope,p.revision,p.received_at_ms,
          CASE WHEN b.trigger_id IS NOT NULL THEN json_array(b.scope_key,b.estimated_nano,b.turn_mode,a.id,a.kind,
             a.owner,a.project_id,a.timezone,a.schedule,a.config_json,a.enabled,a.updated_at_ms) END
         FROM budget_reservations r
         LEFT JOIN dispatches d ON d.id=r.dispatch_id AND d.environment_id='local'
         LEFT JOIN tasks t ON t.id=d.task_id AND d.agent_id=t.agent_id
         LEFT JOIN runs x ON x.id=t.run_id AND x.coordinator_principal='desktop-human' AND x.project_id=?3 AND x.lead_agent=?4
         LEFT JOIN automation_run_budgets b ON b.run_id=x.id AND b.scope_key=r.scope_key
         LEFT JOIN automation_triggers a ON a.id=b.trigger_id
         LEFT JOIN billing_turn_statements p ON p.dispatch_id=r.dispatch_id AND p.reservation_turn_id=r.turn_id
           AND p.revision=(SELECT max(q.revision) FROM billing_turn_statements q
            WHERE q.dispatch_id=r.dispatch_id AND q.reservation_turn_id=r.turn_id)
         WHERE r.scope_key=?1 AND r.reset_at_ms=?2 AND r.dispatch_id!='__policy__'
         ORDER BY r.dispatch_id,r.turn_id LIMIT ?5"
    ).map_err(|_|invalid())?;
    statement
        .query_map(
            params![
                scope,
                reset,
                origin.project,
                origin.lead,
                MAX_TURNS as i64 + 1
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

impl Origin {
    fn matches(&self, s: &OrchestrationStore, turn: &Turn, run: &str, scope: &str) -> Result<bool> {
        let Some(actual) = turn.run.as_deref() else {
            return Ok(false);
        };
        match self.trigger.as_deref() {
            Some(id) => Ok(actual != run && turn.trigger.as_deref() == Some(id)),
            None if actual == run => Ok(true),
            None => {
                // An occurrence can have the original Run's scope explicitly
                // assigned by its owner. A same-project Run alone is insufficient.
                let Some(id) = turn.trigger.as_deref() else {
                    return Ok(false);
                };
                let valid=s.conn.query_row(
                    "SELECT 1 FROM automation_triggers WHERE id=?1 AND owner='desktop-human' AND project_id=?2
                     AND json_extract(config_json,'$.budgetScopeKey')=?3 AND json_extract(config_json,'$.leadAgent')=?4",
                    params![id,self.project,scope,self.lead],|_|Ok(())).optional().map_err(|_|invalid())?;
                Ok(valid.is_some())
            }
        }
    }
}

pub(super) fn signed(
    s: &OrchestrationStore,
    run: &str,
    scope: &str,
    reset: i64,
    now: i64,
) -> Result<Option<Evidence>> {
    let origin = origin(s, run, scope)?;
    let rows = turns(s, scope, reset, &origin)?;
    if rows.is_empty() || rows.len() > MAX_TURNS {
        return Ok(None);
    }
    let mut accepted: Option<(Balance, Balance)> = None;
    let mut digest = Sha256::new();
    digest.update(b"taomni.subscription.signed-turns.v1\0");
    digest.update(serde_json::json!([origin.lead, origin.project, origin.binding]).to_string());
    for turn in rows {
        let (Some(raw), Some(agent), Some(revision), Some(received)) = (
            turn.envelope.as_deref(),
            turn.agent.as_deref(),
            turn.revision,
            turn.received,
        ) else {
            return Ok(None);
        };
        if !origin.matches(s, &turn, run, scope)? {
            return Ok(None);
        }
        let bill: Statement = authenticate(raw)?;
        if bill.profile_generation != s.generation()
            || bill.dispatch_id != turn.dispatch
            || bill.reservation_turn_id != turn.turn
            || bill.revision != revision
            || bill.issued_at_ms > now
            || bill.cycle_end_ms != reset
            || !resolve_provider_model(agent, None)
                .is_ok_and(|m| m.provider_instance == bill.identity.provider)
            || !resolve_provider_model(&origin.lead, None)
                .is_ok_and(|m| m.provider_instance == bill.identity.provider)
        {
            return Ok(None);
        }
        bill.validate(s, received)?;
        if accepted.is_none() {
            accepted = pair(
                s,
                &bill.identity.account,
                &bill.identity.provider,
                reset,
                now,
            )?;
        }
        let Some((previous, _)) = &accepted else {
            return Ok(None);
        };
        if previous.identity.account != bill.identity.account
            || previous.identity.provider != bill.identity.provider
            || previous.identity.issuer != bill.identity.issuer
            || previous.currency != bill.currency
            || previous.cycle_start_ms != bill.cycle_start_ms
            || bill
                .subscription
                .as_ref()
                .is_none_or(|v| v.plan_id != previous.plan_id)
        {
            return Ok(None);
        }
        digest.update(
            serde_json::json!([
                turn.run,
                turn.trigger,
                turn.schedule,
                received,
                hex::encode(Sha256::digest(raw.as_bytes()))
            ])
            .to_string(),
        );
    }
    Ok(accepted.map(|(previous, current)| Evidence {
        previous,
        current,
        digest: hex::encode(digest.finalize()),
    }))
}
