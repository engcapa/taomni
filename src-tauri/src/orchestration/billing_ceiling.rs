//! A reviewed issuer can explicitly guarantee an inclusive price ceiling for
//! a single Messages request. The only network path independently caps the
//! number of requests. Never derive this bound from a rate estimate, the CLI
//! stop flag, an ordinary credential issuer or unsigned account metadata.
use super::{
    billing_identity::{Identity, invalid},
    contract::OrchestrationError,
    scheduler::store_err,
    store::OrchestrationStore,
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

type Result<T> = std::result::Result<T, OrchestrationError>;
const MAX_NANO: u128 = 999_999_999_999_999_999;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Ceiling {
    pub request_nano_usd: String,
    pub requests: u32,
    pub total_nano_usd: String,
}

impl Ceiling {
    pub(super) fn from_proof(identity: &Identity, price: &str, requests: u32) -> Result<Self> {
        if !identity.can_guarantee_charge()? || !(1..=16).contains(&requests) {
            return Err(invalid());
        }
        let amount = price.parse::<u128>().map_err(|_| invalid())?;
        if amount == 0 || amount.to_string() != price {
            return Err(invalid());
        }
        let total = amount
            .checked_mul(u128::from(requests))
            .filter(|n| *n <= MAX_NANO)
            .ok_or_else(invalid)?;
        Ok(Self {
            request_nano_usd: price.into(),
            requests,
            total_nano_usd: total.to_string(),
        })
    }

    pub(super) fn fits(&self, spec: &Value) -> bool {
        let expected = spec["estimatedTurnNano"]
            .as_str()
            .and_then(|n| n.parse::<u128>().ok());
        matches!((self.total_nano_usd.parse::<u128>(),expected),
            (Ok(cap),Some(turn)) if cap>0 && cap<=turn && turn<=MAX_NANO)
    }
}

// Quarantine is tied to a reviewed provider/issuer/key, not a user, slot
// or model name. Credential rotation must not silently lift a breach.
fn authority_ref(identity: &Identity) -> String {
    let key = json!([
        "taomni.billing.ceiling.v1",
        identity.provider,
        identity.issuer,
        identity.key_id
    ]);
    hex::encode(Sha256::digest(key.to_string().as_bytes()))
}

fn turn(epoch: i64) -> Result<String> {
    match epoch {
        1 => Ok("turn-1".into()),
        2.. => Ok(format!("resume-{epoch}")),
        _ => Err(invalid()),
    }
}

impl OrchestrationStore {
    pub(super) fn verify_charge_issuer(&self, identity: &Identity) -> Result<()> {
        let blocked: bool = self
            .conn
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM model_charge_breaches WHERE authority_ref=?1)",
                [authority_ref(identity)],
                |r| r.get(0),
            )
            .map_err(|e| store_err("check model charge authority", e))?;
        if blocked {
            return Err(invalid());
        }
        Ok(())
    }

    pub(super) fn bind_model_ceiling(
        &self,
        dispatch: &str,
        epoch: i64,
        identity: &Identity,
        ceiling: &Ceiling,
        witness: &str,
    ) -> Result<()> {
        let expected = Ceiling::from_proof(identity, &ceiling.request_nano_usd, ceiling.requests)?;
        if expected != *ceiling {
            return Err(invalid());
        }
        self.verify_charge_issuer(identity)?;
        self.conn
            .execute(
                "INSERT INTO model_turn_ceilings(dispatch_id,turn_id,authority_ref,proof_digest,
                request_nano_usd,max_requests,total_nano_usd)
             VALUES(?1,?2,?3,?4,?5,?6,?7)",
                params![
                    dispatch,
                    turn(epoch)?,
                    authority_ref(identity),
                    witness,
                    ceiling.request_nano_usd,
                    ceiling.requests,
                    ceiling.total_nano_usd
                ],
            )
            .map_err(|e| store_err("bind signed model ceiling", e))?;
        Ok(())
    }

    #[cfg(target_os = "linux")]
    pub(super) fn verify_model_ceiling(
        &self,
        dispatch: &str,
        epoch: i64,
        identity: &Identity,
        ceiling: &Ceiling,
        witness: &str,
    ) -> Result<()> {
        self.verify_charge_issuer(identity)?;
        let ok: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM model_turn_ceilings
             WHERE dispatch_id=?1 AND turn_id=?2 AND authority_ref=?3 AND proof_digest=?4
              AND request_nano_usd=?5 AND max_requests=?6 AND total_nano_usd=?7)",
                params![
                    dispatch,
                    turn(epoch)?,
                    authority_ref(identity),
                    witness,
                    ceiling.request_nano_usd,
                    ceiling.requests,
                    ceiling.total_nano_usd
                ],
                |r| r.get(0),
            )
            .map_err(|e| store_err("verify signed model ceiling", e))?;
        if !ok {
            return Err(invalid());
        }
        Ok(())
    }

    /// Always retain the verified charge, including a charge above the
    /// guarantee. New approvals must stop even if a later credit arrives.
    pub(super) fn reconcile_model_ceiling(
        &mut self,
        dispatch: &str,
        turn: &str,
        revision: i64,
        actual: u128,
        now: i64,
    ) -> Result<()> {
        let Some((authority,maximum))=self.conn.query_row(
            "SELECT authority_ref,total_nano_usd FROM model_turn_ceilings WHERE dispatch_id=?1 AND turn_id=?2",
            params![dispatch,turn], |r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))
        ).optional().map_err(|e|store_err("lookup billed turn ceiling",e))?
        else {return Ok(());};
        if actual <= maximum.parse::<u128>().map_err(|_| invalid())? {
            return Ok(());
        }
        let changed=self.conn.execute(
            "INSERT INTO model_charge_breaches(dispatch_id,turn_id,revision,authority_ref,actual_nano_usd,detected_at)
             VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(dispatch_id,turn_id,revision) DO NOTHING",
            params![dispatch,turn,revision,authority,actual.to_string(),now]
        ).map_err(|e|store_err("record signed model charge violation",e))?;
        if changed == 1 {
            self.append_event(
                None,
                dispatch,
                revision,
                "usage.ceiling_exceeded",
                &json!({"dispatchId":dispatch,"turn":turn,"revision":revision,
                    "ceilingNano":maximum,"budgetNano":actual.to_string()}),
                now,
            )
            .map_err(|_| invalid())?;
        }
        Ok(())
    }

    pub(super) fn model_ceiling_history(
        &self,
        dispatch: &str,
        turn: &str,
    ) -> Result<Option<Value>> {
        self.conn
            .query_row(
                "SELECT total_nano_usd,EXISTS(SELECT 1 FROM model_charge_breaches b
                WHERE b.dispatch_id=c.dispatch_id AND b.turn_id=c.turn_id)
             FROM model_turn_ceilings c WHERE dispatch_id=?1 AND turn_id=?2",
                params![dispatch, turn],
                |r| {
                    Ok(json!({"totalNanoUsd":r.get::<_,String>(0)?,
                "breached":r.get::<_,bool>(1)?}))
                },
            )
            .optional()
            .map_err(|e| store_err("read model ceiling history", e))
    }
}
