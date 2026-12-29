//! Independent schedules outlive the active Run used to register them.
//! Establish ownership from Core's trigger, funded occurrence and bound
//! dispatch. Never recover a Run id from a prefix or expose a Vault reference.
use super::{OrchestrationStore, Result, fingerprint, invalid};
use crate::orchestration::{
    automation_budget, automation_loop, automation_rt, billing_admission,
    billing_receipts::Statement, scheduler::MAX_PARENT_DEPTH,
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration::billing_receipts::entitlement) struct Trigger {
    pub(super) id: String,
    kind: String,
    pub(super) project_id: String,
}

fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

pub(super) struct Registration<'a> {
    trigger: &'a Trigger,
    pub lead: String,
    pub binding: String,
    slot: Option<i64>,
    proof: Option<String>,
    seen: BTreeMap<String, String>,
    events: BTreeSet<String>,
}

impl Trigger {
    pub(super) fn check(&self, scope: &str) -> Result<()> {
        if !identifier(&self.id)
            || self.project_id.trim().is_empty()
            || !matches!(self.kind.as_str(), "cron" | "webhook")
            || scope != format!("trigger:{}", self.id)
        {
            return Err(invalid());
        }
        Ok(())
    }

    pub(super) fn registration(
        &self,
        s: &OrchestrationStore,
        scope: &str,
    ) -> Result<Registration<'_>> {
        self.check(scope)?;
        let (raw,zone,schedule,slot,binding):(String,String,String,Option<i64>,String)=s.conn.query_row(
            "SELECT config_json,timezone,schedule,last_slot_sec,
               json_array(id,kind,project_id,owner,timezone,schedule,config_json,enabled,updated_at_ms,
                 last_slot_sec,blocked_slot_sec,blocked_reason)
             FROM automation_triggers
             WHERE id=?1 AND owner='desktop-human' AND kind=?2 AND project_id=?3",
            params![self.id,self.kind,self.project_id],
            |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)),
        ).map_err(|_|invalid())?;
        let cfg: Value = serde_json::from_str(&raw).map_err(|_| invalid())?;
        let lead = cfg["leadAgent"].as_str().ok_or_else(invalid)?.to_owned();
        if cfg
            .get("budgetScopeKey")
            .is_some_and(|v| v.as_str() != Some(scope))
            || !automation_rt::explicit_credentials_proven(&cfg)
            || (self.kind == "cron" && !automation_loop::valid_schedule(&schedule, &zone))
            || (self.kind == "webhook"
                && !cfg["secretRef"]
                    .as_str()
                    .and_then(|v| v.strip_prefix("vault:"))
                    .is_some_and(|v| uuid::Uuid::parse_str(v).is_ok()))
        {
            return Err(invalid());
        }
        automation_budget::template_valid(s, &self.id, "desktop-human", &self.project_id, &cfg)?;
        let proof = match cfg.get("billingProof") {
            None | Some(Value::Null) => None,
            Some(Value::String(key)) if digest(key) => Some(key.clone()),
            _ => return Err(invalid()),
        };
        Ok(Registration {
            trigger: self,
            lead,
            binding: hex::encode(fingerprint(&json!(binding))),
            slot,
            proof,
            seen: BTreeMap::new(),
            events: BTreeSet::new(),
        })
    }
}

struct Root {
    id: String,
    branch: String,
    raw: String,
    estimate: String,
    mode: String,
    proof: Option<String>,
}

impl Registration<'_> {
    pub(super) fn count(&self) -> usize {
        self.seen.len()
    }

    fn root(
        &self,
        s: &OrchestrationStore,
        run: &str,
        bill: &Statement,
        scope: &str,
    ) -> Result<Option<Root>> {
        // A task in the same project or even another root in the same Run
        // cannot substitute for the root that created this occurrence.
        s.conn
            .query_row(
                "WITH RECURSIVE path(id,parent,depth) AS (
               SELECT t.id,t.parent_task_id,t.depth FROM tasks t
               JOIN dispatches d ON d.task_id=t.id
               WHERE d.id=?1 AND t.run_id=?2 AND t.depth BETWEEN 0 AND ?3
               UNION ALL
               SELECT p.id,p.parent_task_id,p.depth FROM path child
               JOIN tasks p ON p.id=child.parent AND p.run_id=?2
               WHERE child.depth>0 AND p.depth=child.depth-1)
             SELECT r.id,r.branch,r.spec_json,b.estimated_nano,b.turn_mode,a.proof_key
             FROM path JOIN tasks r ON r.id=path.id
             JOIN automation_run_budgets b ON b.run_id=r.run_id
             LEFT JOIN automation_billing_pins a ON a.run_id=b.run_id
             WHERE path.parent IS NULL AND path.depth=0 AND r.agent_id=?4
               AND b.trigger_id=?5 AND b.scope_key=?6",
                params![
                    bill.dispatch_id,
                    run,
                    MAX_PARENT_DEPTH,
                    self.lead,
                    self.trigger.id,
                    scope
                ],
                |r| {
                    Ok(Root {
                        id: r.get(0)?,
                        branch: r.get(1)?,
                        raw: r.get(2)?,
                        estimate: r.get(3)?,
                        mode: r.get(4)?,
                        proof: r.get(5)?,
                    })
                },
            )
            .optional()
            .map_err(|_| invalid())
    }

    fn fired(
        &self,
        s: &OrchestrationStore,
        spec: &Value,
        bill: &Statement,
    ) -> Result<Option<(String, Value)>> {
        if self.trigger.kind == "cron" {
            let Some(slot) = spec["slotSec"].as_i64() else {
                return Ok(None);
            };
            if slot < 0
                || slot % 60 != 0
                || self.slot.is_none_or(|last| last < slot)
                || slot > bill.issued_at_ms / 1000
                || spec.get("deliveryId").is_some()
            {
                return Ok(None);
            }
            return Ok(Some((slot.to_string(), json!(slot))));
        }
        let Some(delivery) = spec["deliveryId"].as_str().filter(|v| identifier(v)) else {
            return Ok(None);
        };
        if spec.get("slotSec").is_some() {
            return Ok(None);
        }
        // Ingress authenticated the original bytes. Only the fired receipt
        // and digest are retained, never the request body or signing secret.
        let record: Option<(String,i64)>=s.conn.query_row(
            "SELECT payload_sha256,received_at_ms FROM webhook_deliveries
             WHERE trigger_id=?1 AND delivery_id=?2 AND state='fired' AND payload_sha256 IS NOT NULL",
            params![self.trigger.id,delivery],|r| Ok((r.get(0)?,r.get(1)?))
        ).optional().map_err(|_|invalid())?;
        let Some((body, received)) = record else {
            return Ok(None);
        };
        if !digest(&body) || !(0..=bill.issued_at_ms).contains(&received) {
            return Ok(None);
        }
        Ok(Some((delivery.into(), json!([delivery, body, received]))))
    }

    pub(super) fn verify(
        &mut self,
        s: &OrchestrationStore,
        run: &str,
        bill: &Statement,
        scope: &str,
    ) -> Result<Option<String>> {
        let Some(root) = self.root(s, run, bill, scope)? else {
            return Ok(None);
        };
        let spec: Value = serde_json::from_str(&root.raw).map_err(|_| invalid())?;
        let key = billing_admission::proof_key(&bill.identity)?;
        if spec["kind"] != self.trigger.kind
            || spec["triggerId"] != self.trigger.id
            || spec["budgetScopeKey"] != scope
            || spec["strictBudget"] != true
            || spec["planOnly"] != false
            || spec["estimatedTurnNano"] != root.estimate
            || spec["turnMode"] != root.mode
            || !matches!(root.mode.as_str(), "reserve" | "strict")
            || !root
                .estimate
                .parse::<u64>()
                .is_ok_and(|n| n > 0 && n <= 999_999_999_999_999_999)
            || root.proof != self.proof
            || root.proof.as_ref().is_some_and(|expected| expected != &key)
        {
            return Ok(None);
        }
        let Some((event, fired)) = self.fired(s, &spec, bill)? else {
            return Ok(None);
        };
        if root.branch != format!("{}/{}/{}", self.trigger.kind, self.trigger.id, event) {
            return Ok(None);
        }
        let Some(login) = login_evidence(s, bill, &key)? else {
            return Ok(None);
        };
        let receipt = hex::encode(fingerprint(&json!([
            root.id,
            root.branch,
            root.raw,
            root.proof,
            fired
        ])));
        if let Some(previous) = self.seen.get(run) {
            if previous != &receipt {
                return Ok(None);
            }
        } else {
            if !self.events.insert(event) {
                return Ok(None);
            }
            self.seen.insert(run.to_owned(), receipt.clone());
        }
        Ok(Some(hex::encode(fingerprint(&json!([receipt, login])))))
    }
}

// Historical verification must use the reservation's exact signed identity.
// An unpinned template still needs a dispatch pin and its persisted witness.
// Reading the active login here would assign past work to the wrong account.
fn login_evidence(s: &OrchestrationStore, bill: &Statement, key: &str) -> Result<Option<Value>> {
    let encoded = serde_json::to_string(&bill.identity).map_err(|_| invalid())?;
    let pins:Option<(i64,i64,i64,i64)>=s.conn.query_row(
        "SELECT COUNT(*),MIN(epoch),MAX(epoch),MIN(verified_at_ms)
         FROM dispatch_billing_pins WHERE dispatch_id=?1
         HAVING COUNT(*)>0 AND MIN(verified_at_ms) BETWEEN 0 AND ?2
           AND COUNT(*)=SUM(CASE WHEN profile_generation=?3 AND identity_json=?4 THEN 1 ELSE 0 END)",
        params![bill.dispatch_id,bill.issued_at_ms,s.generation(),encoded],
        |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)),
    ).optional().map_err(|_|invalid())?;
    let Some(pins) = pins else { return Ok(None) };
    let witness: Option<String> = s
        .conn
        .query_row(
            "SELECT value_json FROM settings WHERE key=?1",
            [format!("provider.witness.v1.{key}")],
            |r| r.get(0),
        )
        .optional()
        .map_err(|_| invalid())?;
    let Some(witness) = witness
        .and_then(|raw| serde_json::from_str::<String>(&raw).ok())
        .filter(|v| digest(v))
    else {
        return Ok(None);
    };
    Ok(Some(json!([key, pins, witness])))
}
