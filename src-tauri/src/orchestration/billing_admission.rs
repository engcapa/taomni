//! The supervisor alone can narrow account ceilings. A template, an observed
//! profile label and a scanner record cannot select a cheaper funding source.
use super::{
    billing_identity::{Identity, invalid, token},
    contract::OrchestrationError,
    scheduler::{ClaimedDispatch, store_err},
    store::OrchestrationStore,
};
use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::cell::RefCell;

type Result<T> = std::result::Result<T, OrchestrationError>;

pub(super) struct Pin {
    dispatch: String,
    identity: Identity,
}

tokio::task_local! {
    static MANAGED_CLAIM: RefCell<Option<Pin>>;
    static EXPECTED: Option<Pin>;
}

pub(super) fn claim(
    store: &mut OrchestrationStore,
    managed: bool,
    now: i64,
) -> Result<Option<(ClaimedDispatch, Option<Pin>)>> {
    if !managed {
        return Ok(store.claim_next(now)?.map(|claim| (claim, None)));
    }
    MANAGED_CLAIM.sync_scope(RefCell::new(None),||{
        let Some(claim)=store.claim_next(now)? else{return Ok(None)};
        let pin=MANAGED_CLAIM.with(|slot|slot.take()).filter(|p|p.dispatch==claim.dispatch_id);
        if let Some(p)=&pin{
            store.conn.execute("INSERT INTO dispatch_billing_pins(dispatch_id,epoch,profile_generation,identity_json,verified_at_ms)
                VALUES(?1,?2,?3,?4,?5)",params![p.dispatch,claim.epoch,store.generation,serde_json::to_string(&p.identity).map_err(|_|invalid())?,now])
                .map_err(|e|store_err("record billing reservation identity",e))?;
        }
        Ok(Some((claim,pin)))
    })
}

pub(super) async fn launch<F: Future>(pin: Option<Pin>, future: F) -> F::Output {
    EXPECTED.scope(pin, future).await
}

#[cfg(target_os = "linux")]
pub(super) fn verify_launch(dispatch: &str, identity: Option<&Identity>) -> Result<()> {
    EXPECTED
        .try_with(|pin| {
            if pin
                .as_ref()
                .is_some_and(|p| p.dispatch != dispatch || Some(&p.identity) != identity)
            {
                return Err(invalid());
            }
            Ok(())
        })
        .unwrap_or(Ok(()))
}

#[cfg(target_os = "linux")]
pub(super) fn attested_launch(dispatch: &str) -> bool {
    EXPECTED
        .try_with(|p| p.as_ref().is_some_and(|pin| pin.dispatch == dispatch))
        .unwrap_or(false)
}

fn proof_key(identity: &Identity) -> Result<String> {
    Ok(hex::encode(Sha256::digest(
        serde_json::to_vec(identity).map_err(|_| invalid())?,
    )))
}

pub(super) fn applies(scope: &str, account: &str) -> bool {
    let Some(selector) = scope.strip_prefix("account:").or_else(|| {
        scope
            .strip_prefix("acct:")
            .and_then(|s| s.split_once('|').map(|(a, _)| a))
    }) else {
        return true;
    };
    // Preserve all legacy selectors of uncertain meaning.
    !token(selector) || selector == account
}

impl OrchestrationStore {
    // A provisioner can rotate a key or reissue a proof for a later
    // generation. Never switch accounts in-place or roll a new reservation
    // back to an older identity. Historical invoices still use their own pin.
    pub(super) fn check_login_generation(&self, login: &Identity) -> Result<()> {
        let conflict: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(
                SELECT 1 FROM dispatch_billing_pins
                 WHERE json_extract(identity_json,'$.provider')=?1
                   AND json_extract(identity_json,'$.issuer')=?2
                   AND json_extract(identity_json,'$.instance')=?3
                   AND (json_extract(identity_json,'$.account') IS NOT ?4
                     OR json_type(identity_json,'$.generation') IS NOT 'integer'
                     OR json_extract(identity_json,'$.generation')>?5
                     OR (json_extract(identity_json,'$.generation')=?5
                       AND (json_extract(identity_json,'$.keyId') IS NOT ?6
                         OR json_extract(identity_json,'$.proofId') IS NOT ?7))))",
                params![
                    login.provider,
                    login.issuer,
                    login.instance,
                    login.account,
                    login.generation,
                    login.key_id,
                    login.proof_id
                ],
                |row| row.get(0),
            )
            .map_err(|e| store_err("verify login generation", e))?;
        if conflict {
            return Err(invalid());
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    fn verified_login(&self, agent: &str, now: i64) -> Result<Option<Identity>> {
        let Some(path) = self
            .conn
            .path()
            .map(std::path::Path::new)
            .filter(|p| p.file_name() == Some("orchestration.db".as_ref()))
        else {
            return Ok(None);
        };
        let Ok(model) = super::supervisor_actors::resolve_provider_model(agent, None) else {
            return Ok(None);
        };
        let login = super::provider_home::login_identity(
            path.parent().ok_or_else(invalid)?,
            model.provider_instance,
            now,
        )?;
        if let Some(identity) = &login {
            self.check_login_generation(identity)?;
        }
        Ok(login)
    }

    #[cfg(not(target_os = "linux"))]
    fn verified_login(&self, _agent: &str, _now: i64) -> Result<Option<Identity>> {
        Ok(None)
    }

    pub(super) fn registration_billing_proof(
        &self,
        agent: &str,
        now: i64,
    ) -> Result<Option<String>> {
        self.verified_login(agent, now)?
            .as_ref()
            .map(proof_key)
            .transpose()
    }

    pub(super) fn template_billing_account(
        &self,
        trigger_scope: &str,
        agent: &str,
        now: i64,
    ) -> Result<Option<String>> {
        let Some(trigger) = trigger_scope.strip_prefix("trigger:") else {
            return Ok(None);
        };
        let pin:Option<String>=self.conn.query_row("SELECT json_extract(config_json,'$.billingProof') FROM automation_triggers WHERE id=?1 AND json_extract(config_json,'$.leadAgent')=?2",params![trigger,agent],|r|r.get(0))
            .optional().map_err(|e|store_err("check trigger billing proof",e))?.flatten();
        let Some(pin) = pin else { return Ok(None) };
        let Some(login) = self.verified_login(agent, now)? else {
            return Err(invalid());
        };
        if proof_key(&login)? != pin {
            return Err(invalid());
        }
        Ok(Some(login.account))
    }

    pub(super) fn check_billing_pin(
        &self,
        dispatch: &str,
        identity: Option<&Identity>,
    ) -> Result<()> {
        let prior:Option<(String,String)>=self.conn.query_row(
            "SELECT profile_generation,identity_json FROM dispatch_billing_pins WHERE dispatch_id=?1 ORDER BY epoch DESC LIMIT 1",
            [dispatch],|r|Ok((r.get(0)?,r.get(1)?))).optional().map_err(|e|store_err("read billing reservation identity",e))?;
        if let Some((generation, raw)) = prior {
            let expected: Identity = serde_json::from_str(&raw).map_err(|_| invalid())?;
            if generation != self.generation || identity != Some(&expected) {
                return Err(invalid());
            }
        }
        Ok(())
    }

    pub(super) fn bind_claim_scopes(
        &self,
        agent: &str,
        dispatch: &str,
        explicit: Option<&str>,
        origins: &[String],
        automation: &[String],
        scopes: &mut Vec<String>,
        now: i64,
    ) -> Result<()> {
        let managed = MANAGED_CLAIM.try_with(|slot| slot.replace(None)).is_ok();
        let account_limit = scopes
            .iter()
            .any(|s| super::budget_scope::requires_account_attestation(s));
        let mut required: Option<Option<String>> = None;
        for run in automation {
            let (initial,current):(Option<String>,Option<String>)=self.conn.query_row(
                "SELECT p.proof_key,json_extract(t.config_json,'$.billingProof') FROM automation_run_budgets b
                 JOIN automation_triggers t ON t.id=b.trigger_id LEFT JOIN automation_billing_pins p ON p.run_id=b.run_id
                 WHERE b.run_id=?1",[run],|r|Ok((r.get(0)?,r.get(1)?))).map_err(|e|store_err("check occurrence billing proof",e))?;
            if initial != current
                || (account_limit && initial.is_none())
                || required.as_ref().is_some_and(|key| key != &initial)
            {
                return Err(invalid());
            }
            required = Some(initial);
        }
        let required = required.flatten();
        if !managed && required.is_some() {
            return Err(invalid());
        }
        if !managed {
            return Ok(());
        }
        let login = self.verified_login(agent, now)?;
        self.check_billing_pin(dispatch, login.as_ref())?;
        if let Some(pin) = required {
            if proof_key(login.as_ref().ok_or_else(invalid)?)? != pin {
                return Err(invalid());
            }
        }
        if let Some(identity) = login {
            scopes.retain(|s| {
                Some(s.as_str()) == explicit || origins.contains(s) || applies(s, &identity.account)
            });
            MANAGED_CLAIM.with(|slot| {
                slot.replace(Some(Pin {
                    dispatch: dispatch.into(),
                    identity,
                }))
            });
        }
        Ok(())
    }
}
