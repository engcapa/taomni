//! Approval authority for the credential-free local text transport lives in
//! an owner-only store, separately from caller-supplied task metadata.
use super::{Pin, unavailable};
use crate::orchestration::{
    contract::{AuthenticatedPrincipal, OrchestrationError},
    domain_auth,
    store::OrchestrationStore,
};
use rusqlite::params;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

type Result<T> = std::result::Result<T, OrchestrationError>;

// Do not consult a login directory or let an existing paid dispatch
// change its accounting identity while the offline program is resident.
#[cfg(any(target_os = "linux", test))]
pub(in crate::orchestration) fn unbilled(
    store: &OrchestrationStore,
    dispatch: &str,
    needs_login: bool,
    broker: bool,
    indirect: bool,
) -> Result<()> {
    if dispatch.is_empty() || needs_login || broker || indirect {
        return Err(unavailable());
    }
    let paid: bool = store
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM dispatch_billing_pins WHERE dispatch_id=?1)
            OR EXISTS(SELECT 1 FROM billing_identities WHERE dispatch_id=?1)
            OR EXISTS(SELECT 1 FROM settings WHERE key='provider.slot.v1.'||?1)",
            [dispatch],
            |row| row.get(0),
        )
        .map_err(|_| unavailable())?;
    if paid {
        return Err(unavailable());
    }
    Ok(())
}

fn key(task: &str) -> String {
    format!("acp.text.plan.v1.{task}")
}

pub(in crate::orchestration) fn remember(
    store: &OrchestrationStore,
    principal: &AuthenticatedPrincipal,
    run: &str,
    approved: Option<&[String]>,
    reference: Option<&Value>,
    now: i64,
) -> Result<()> {
    if !cfg!(any(windows, target_os = "macos", target_os = "linux")) && reference.is_none() {
        return Ok(());
    }
    let agent: String = store
        .conn
        .query_row("SELECT lead_agent FROM runs WHERE id=?1", [run], |r| {
            r.get(0)
        })
        .map_err(|_| unavailable())?;
    if !super::requested(&agent) {
        return if reference.is_some() {
            Err(unavailable())
        } else {
            Ok(())
        };
    }
    let pin = Pin::configured()?;
    if !pin.text_only() {
        // Regular Linux peers still use the original worker contract.
        return if cfg!(target_os = "linux") && reference.is_none() {
            Ok(())
        } else {
            Err(unavailable())
        };
    }
    pin.record_text_approval(store, principal, run, approved, reference, now)
}

impl Pin {
    fn proof(&self, store: &OrchestrationStore, task: &str) -> Result<(String, String, i64)> {
        let (run,project,base,objective,at):(String,String,String,String,i64)=store.conn.query_row(
            "SELECT r.id,r.project_id,r.base_ref,r.objective,json_extract(t.spec_json,'$.approvedAtMs')
             FROM tasks t JOIN runs r ON r.id=t.run_id WHERE t.id=?1",
            [task],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))
        ).map_err(|_|unavailable())?;
        let mut body = json!([
            "taomni.acp.text.v1",
            store.generation(),
            run,
            task,
            project,
            base,
            objective,
            at,
            self.binding()
        ]);
        if let Some(reference) = crate::orchestration::acp_document::bound(store, task)? {
            body = json!(["taomni.acp.text.document.v1", body, reference]);
        }
        let value = json!(hex::encode(Sha256::digest(body.to_string()))).to_string();
        Ok((run, value, at))
    }

    pub(in crate::orchestration) fn record_text_approval(
        &self,
        store: &OrchestrationStore,
        principal: &AuthenticatedPrincipal,
        run: &str,
        approved: Option<&[String]>,
        reference: Option<&Value>,
        now: i64,
    ) -> Result<()> {
        if !self.text_only()
            || !domain_auth::is_desktop_human(principal)
            || principal.channel != "desktop:main"
            || approved.is_none_or(|s| s != ["worktree:read"])
            || reference.and_then(Value::as_str) != Some(self.binding().as_str())
            || store.conn.is_autocommit()
        {
            return Err(unavailable());
        }
        let task: String = store
            .conn
            .query_row("SELECT id FROM tasks WHERE run_id=?1", [run], |r| r.get(0))
            .map_err(|_| unavailable())?;
        self.check_text_task(store, &task, "acp-v2")?;
        let (stored, value, at) = self.proof(store, &task)?;
        if stored != run || at != now {
            return Err(unavailable());
        }
        store
            .conn
            .execute(
                "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)",
                params![key(&task), value, now],
            )
            .map_err(|_| unavailable())?;
        Ok(())
    }

    pub(in crate::orchestration) fn verify_text_plan(
        &self,
        store: &OrchestrationStore,
        task: &str,
        agent: &str,
    ) -> Result<()> {
        self.check_text_task(store, task, agent)?;
        let (_, expected, at) = self.proof(store, task)?;
        let ok:bool=store.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM settings WHERE key=?1 AND value_json=?2 AND updated_at=?3)",
            params![key(task),expected,at],|r|r.get(0)).map_err(|_|unavailable())?;
        if !ok {
            return Err(unavailable());
        }
        Ok(())
    }
}

#[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
pub(in crate::orchestration) fn project(store: &OrchestrationStore, tasks: &mut Value) {
    let Some(rows) = tasks.as_array_mut() else {
        return;
    };
    for row in rows {
        if row["agentId"] == "acp-v2"
            && row["state"] == "running"
            && row["dispatchState"] == "active"
            && row["slotHeld"] == false
            && row["attemptCount"] == 1
            && row["planOnly"] == false
            && let (Some(task), Some(dispatch)) =
                (row["id"].as_str(), row["activeDispatchId"].as_str())
        {
            // Only a hint. The live reader must re-check the complete
            // approval, lease and exact operating system session.
            let original: Option<String> = store
                .conn
                .query_row(
                    "SELECT json_extract(t.spec_json,'$.acpPeerRef')
                 FROM tasks t JOIN dispatches d ON d.id=t.active_dispatch_id AND d.task_id=t.id
                 JOIN settings p ON p.key='acp.text.plan.v1.'||t.id
                 JOIN sessions a ON a.dispatch_id=d.id AND a.context_generation=d.epoch
                 WHERE t.id=?1 AND d.id=?2 AND d.epoch BETWEEN 1 AND 8 AND d.slot_held=0 AND d.state='active'
                   AND NOT EXISTS (SELECT 1 FROM resume_queue q WHERE q.dispatch_id=d.id)
                   AND (d.epoch=1 OR EXISTS(SELECT 1 FROM audit_log a
                        WHERE a.operation_id='acp.text.follow.v1.'||d.id||'.'||d.epoch
                        AND a.actor='desktop:main' AND a.policy='acp.text.follow.v1' AND a.decision='approved'))
                   AND d.agent_id='acp-v2' AND t.state='running' AND t.agent_id=d.agent_id
                   AND a.foreground_state='idle' AND a.liveness='live' AND a.provider='acp'",
                    params![task, dispatch],
                    |r| r.get(0),
                )
                .ok();
            if let Some(reference) = original.filter(|s| super::digest(s)) {
                row["acpOutputPeerRef"] = json!(reference);
            }
        }
        if row["agentId"] == "acp-v2"
            && row["planOnly"] == true
            && let Some(id) = row["id"].as_str()
        {
            let original: Option<String> = store
                .conn
                .query_row(
                    "SELECT json_extract(spec_json,'$.acpPeerRef') FROM tasks WHERE id=?1",
                    [id],
                    |r| r.get(0),
                )
                .ok();
            row["acpTextPeerRef"] = json!(original.filter(|s| super::digest(s)));
        }
    }
}
