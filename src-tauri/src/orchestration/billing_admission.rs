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

#[cfg(target_os = "linux")]
#[path = "resident_turn_login.rs"]
mod resident;

type Result<T> = std::result::Result<T, OrchestrationError>;

/// Only the PTY review path can construct an ApprovedInput. A turn label
/// supplied by the ordinary scheduler never authorizes a terminal continuation.
pub(super) enum BudgetTurn<'a> {
    Scheduled(&'a str),
    #[cfg(target_os = "linux")]
    Terminal(&'a super::managed_pty::ApprovedInput<'a>),
}

impl BudgetTurn<'_> {
    pub(super) fn id(&self) -> &str {
        match self {
            Self::Scheduled(id) => id,
            #[cfg(target_os = "linux")]
            Self::Terminal(input) => input.id(),
        }
    }
}

#[derive(Clone)]
pub(super) struct Pin {
    dispatch: String,
    identity: Identity,
    witness: String,
    slot: Option<String>,
    ceiling: Option<super::billing_ceiling::Ceiling>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Login {
    pub(super) identity: Identity,
    pub(super) witness: String,
    pub(super) slot: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) ceiling: Option<super::billing_ceiling::Ceiling>,
}

tokio::task_local! {
    static MANAGED_CLAIM: RefCell<Option<Pin>>;
    static EXPECTED: Option<Pin>;
}

#[cfg(test)]
pub(super) fn with_test_claim<T>(
    dispatch: &str,
    identity: Identity,
    witness: String,
    execute: impl FnOnce() -> T,
) -> T {
    let pin = Pin {
        dispatch: dispatch.to_owned(),
        identity,
        witness,
        slot: None,
        ceiling: None,
    };
    MANAGED_CLAIM.sync_scope(RefCell::new(Some(pin)), execute)
}

pub(super) fn reserved_login(dispatch: &str) -> Option<(Identity, String)> {
    MANAGED_CLAIM
        .try_with(|current| {
            let current = current.borrow();
            current
                .as_ref()
                .filter(|p| p.dispatch == dispatch)
                .map(|p| (p.identity.clone(), p.witness.clone()))
        })
        .ok()
        .flatten()
}

pub(super) fn renewal_pin() -> Result<Option<Pin>> {
    EXPECTED.try_with(Clone::clone).map_err(|_| invalid())
}

pub(super) fn with_renewal_pin<T>(pin: Option<Pin>, check: impl FnOnce() -> T) -> T {
    EXPECTED.sync_scope(pin, check)
}

pub(super) fn claim(
    store: &mut OrchestrationStore,
    managed: bool,
    now: i64,
) -> Result<Option<(ClaimedDispatch, Option<Pin>)>> {
    if !managed {
        return Ok(store.claim_next(now)?.map(|claim| (claim, None)));
    }
    #[cfg(target_os = "linux")]
    super::provider_accounts::due(store, now)?;
    MANAGED_CLAIM.sync_scope(RefCell::new(None), || {
        let Some(claim) = store.claim_next(now)? else {
            return Ok(None);
        };
        let pin = MANAGED_CLAIM
            .with(|slot| slot.take())
            .filter(|p| p.dispatch == claim.dispatch_id);
        if let Some(p) = &pin {
            record_pin(store, &claim, p, now)?;
        }
        Ok(Some((claim, pin)))
    })
}

fn record_pin(
    store: &OrchestrationStore,
    claim: &ClaimedDispatch,
    pin: &Pin,
    now: i64,
) -> Result<()> {
    let identity = serde_json::to_string(&pin.identity).map_err(|_| invalid())?;
    store.conn.execute(
        "INSERT INTO dispatch_billing_pins(dispatch_id,epoch,profile_generation,identity_json,verified_at_ms)
         VALUES(?1,?2,?3,?4,?5)",
        params![pin.dispatch,claim.epoch,store.generation,identity,now],
    ).map_err(|e|store_err("record billing reservation identity",e))?;
    store.pin_login_witness(&pin.identity, &pin.witness, now)?;
    if let Some(ceiling) = &pin.ceiling {
        store.bind_model_ceiling(
            &pin.dispatch,
            claim.epoch,
            &pin.identity,
            ceiling,
            &pin.witness,
        )?;
    }
    if let Some(slot) = &pin.slot {
        let location = serde_json::json!(slot).to_string();
        let changed = store
            .conn
            .execute(
                "INSERT INTO settings(key,value_json,updated_at)VALUES(?1,?2,?3)
             ON CONFLICT(key) DO UPDATE SET updated_at=excluded.updated_at
             WHERE settings.value_json=excluded.value_json",
                params![format!("provider.slot.v1.{}", pin.dispatch), location, now],
            )
            .map_err(|e| store_err("pin dispatch login location", e))?;
        if changed != 1 {
            return Err(invalid());
        }
    }
    Ok(())
}

pub(super) fn bounded_claim(dispatch: &str, spec: &serde_json::Value) -> bool {
    MANAGED_CLAIM
        .try_with(|cell| {
            cell.borrow()
                .as_ref()
                .filter(|pin| pin.dispatch == dispatch)
                .and_then(|pin| pin.ceiling.as_ref())
                .is_some_and(|bound| bound.fits(spec))
        })
        .unwrap_or(false)
}

pub(super) async fn launch<F: Future>(pin: Option<Pin>, future: F) -> F::Output {
    EXPECTED.scope(pin, future).await
}

#[cfg(target_os = "linux")]
pub(super) fn launch_slot(dispatch: &str) -> Result<Option<String>> {
    EXPECTED
        .try_with(|pin| match pin {
            Some(p) if p.dispatch != dispatch => Err(invalid()),
            Some(p) => Ok(p.slot.clone()),
            None => Ok(None),
        })
        .unwrap_or(Ok(None))
}

#[cfg(target_os = "linux")]
pub(super) fn verify_proof(dispatch: &str, witness: Option<&str>) -> Result<()> {
    EXPECTED
        .try_with(|pin| {
            if pin.as_ref().is_some_and(|p| p.dispatch != dispatch)
                || pin.as_ref().map(|p| p.witness.as_str()) != witness
            {
                return Err(invalid());
            }
            Ok(())
        })
        .unwrap_or(Ok(()))
}

#[cfg(target_os = "linux")]
pub(super) fn verify_launch(dispatch: &str, identity: Option<&Identity>) -> Result<()> {
    EXPECTED
        .try_with(|pin| {
            if pin.as_ref().is_some_and(|p| p.dispatch != dispatch)
                || pin.as_ref().map(|p| &p.identity) != identity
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

pub(super) fn proof_key(identity: &Identity) -> Result<String> {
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

pub(super) fn instance_key(login: &Identity) -> String {
    let subject = serde_json::json!([login.provider, login.issuer, login.instance]);
    format!(
        "provider.instance.v1.{}",
        hex::encode(Sha256::digest(subject.to_string()))
    )
}

impl OrchestrationStore {
    pub(super) fn pin_login_witness(
        &self,
        identity: &Identity,
        witness: &str,
        now: i64,
    ) -> Result<()> {
        let key = format!("provider.witness.v1.{}", proof_key(identity)?);
        let changed = self
            .conn
            .execute(
                "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)
             ON CONFLICT(key) DO UPDATE SET updated_at=excluded.updated_at
             WHERE settings.value_json=excluded.value_json",
                params![key, serde_json::json!(witness).to_string(), now],
            )
            .map_err(|e| store_err("record signed login binding", e))?;
        if changed != 1 {
            return Err(invalid());
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    pub(super) fn check_login_witness(&self, identity: &Identity, witness: &str) -> Result<()> {
        let key = format!("provider.witness.v1.{}", proof_key(identity)?);
        let conflict: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM settings WHERE key=?1 AND value_json<>?2)",
                params![key, serde_json::json!(witness).to_string()],
                |r| r.get(0),
            )
            .map_err(|e| store_err("verify signed login binding", e))?;
        if conflict {
            return Err(invalid());
        }
        Ok(())
    }

    // A provisioner can rotate a key or reissue a proof for a later
    // generation. Never switch accounts in-place or roll a new reservation
    // back to an older identity. Historical invoices still use their own pin.
    pub(super) fn check_login_generation(&self, login: &Identity) -> Result<()> {
        let conflict: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(
                SELECT 1 FROM (
                     SELECT identity_json FROM dispatch_billing_pins
                     UNION ALL SELECT value_json FROM settings WHERE key=?8
                 ) WHERE json_extract(identity_json,'$.provider')=?1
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
                    login.proof_id,
                    instance_key(login),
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
    fn owner_login(
        &self,
        provider: &str,
        existing: Option<&str>,
        now: i64,
    ) -> Result<Option<Login>> {
        let profile = self
            .conn
            .path()
            .map(std::path::Path::new)
            .filter(|p| p.file_name() == Some("orchestration.db".as_ref()))
            .and_then(|p| p.parent())
            .ok_or_else(invalid)?;
        super::provider_accounts::login_for(self, profile, provider, existing, now)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn verified_login(
        &self,
        agent: &str,
        existing: Option<&str>,
        now: i64,
    ) -> Result<Option<Login>> {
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
        super::provider_accounts::login_for(
            self,
            path.parent().ok_or_else(invalid)?,
            model.provider_instance,
            existing,
            now,
        )
    }

    #[cfg(not(target_os = "linux"))]
    pub(super) fn verified_login(
        &self,
        _agent: &str,
        _existing: Option<&str>,
        _now: i64,
    ) -> Result<Option<Login>> {
        Ok(None)
    }

    pub(super) fn registration_billing_proof(
        &self,
        agent: &str,
        now: i64,
    ) -> Result<Option<String>> {
        self.verified_login(agent, None, now)?
            .as_ref()
            .map(|login| proof_key(&login.identity))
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
        let Some(login) = self.verified_login(agent, None, now)? else {
            return Err(invalid());
        };
        if proof_key(&login.identity)? != pin {
            return Err(invalid());
        }
        Ok(Some(login.identity.account))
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
        task: &str,
        agent: &str,
        dispatch: &str,
        turn: &BudgetTurn,
        explicit: Option<&str>,
        origins: &[String],
        automation: &[String],
        scopes: &mut Vec<String>,
        now: i64,
    ) -> Result<()> {
        let resumed = turn.id() != "turn-1";
        let managed = MANAGED_CLAIM.try_with(|slot| slot.replace(None)).is_ok();
        super::delegate_plan::check(self, task, managed)?;
        let initial =
            !managed && dispatch == task && matches!(turn, BudgetTurn::Scheduled("delegate-init"));
        let assignment = super::delegate_plan::subplan::alternate::admission(
            self, task, agent, managed, initial, now,
        )?;
        super::budget_cycles::restricted::check_source(
            self, task, dispatch, scopes, origins, automation, explicit, managed, now,
        )?;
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
        let needs_broker: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM tasks,json_each(tasks.requested_scope_json) a
             WHERE tasks.id=?1 AND a.value='model.request')",
                [task],
                |r| r.get(0),
            )
            .map_err(|e| store_err("check model request scope", e))?;
        if needs_broker
            && (!cfg!(target_os = "linux")
                || !automation.is_empty()
                || !self.approved_model_plan(task)?)
        {
            return Err(invalid());
        }
        let terminal = super::pty_catalog::requested(agent);
        let admitted = match turn {
            BudgetTurn::Scheduled(_) => managed && !resumed,
            #[cfg(target_os = "linux")]
            BudgetTurn::Terminal(input) => {
                if !terminal || managed || !resumed || !input.matches(task, dispatch) {
                    return Err(invalid());
                }
                true
            }
        };
        if terminal {
            if !admitted || !automation.is_empty() || account_limit || needs_broker {
                return Err(invalid());
            }
            super::pty_catalog::check(self, task, agent)?;
            return Ok(());
        }
        if agent == "DeepSeek API" && (!managed || !needs_broker || resumed || assignment.is_some())
        {
            return Err(invalid());
        }
        #[cfg(target_os = "linux")]
        if agent == "ACP · Gemini" {
            super::model_gateway::check_gemini_plan(
                self,
                task,
                managed && needs_broker && !resumed,
                now,
            )?;
        }
        if !managed && (required.is_some() || needs_broker) {
            return Err(invalid());
        }
        if !managed {
            return Ok(());
        }
        super::acp_peer::check_claim(self, task, agent)?;
        #[cfg(target_os = "linux")]
        if super::acp_peer::offline(agent) {
            // The text transport never uses the regular ACP login, even
            // if one has been configured for the same provider instance.
            return super::acp_peer::text_plan::unbilled(
                self,
                dispatch,
                account_limit || required.is_some(),
                needs_broker,
                !automation.is_empty() || assignment.is_some(),
            );
        }
        #[cfg(target_os = "linux")]
        if needs_broker && super::model_gateway::limits::waiting(self, task, now)? {
            return Err(OrchestrationError::new(
                super::contract::ErrorCode::ScopeDenied,
                true,
                super::model_gateway::limits::BLOCKED,
            ));
        }
        #[cfg(target_os = "linux")]
        let login = if let Some(provider) = super::provider_label::owner_provider(agent)
            && needs_broker
        {
            let run_id: String = self
                .conn
                .query_row("SELECT run_id FROM tasks WHERE id=?1", [task], |r| r.get(0))
                .map_err(|_| invalid())?;
            if resumed
                || !automation.is_empty()
                || !self.reviewed_owner_model(provider, Some(&run_id), None)?
            {
                return Err(invalid());
            }
            self.owner_login(provider, None, now)?
        } else {
            self.verified_login(agent, resumed.then_some(dispatch), now)?
        };
        #[cfg(not(target_os = "linux"))]
        let login = self.verified_login(agent, resumed.then_some(dispatch), now)?;
        #[cfg(target_os = "linux")]
        if needs_broker
            != super::model_gateway::reserved_slot(login.as_ref().and_then(|l| l.slot.as_deref()))
        {
            return Err(invalid());
        }
        if let Some(assignment) = assignment {
            assignment.match_login(login.as_ref())?;
        }
        self.check_billing_pin(dispatch, login.as_ref().map(|l| &l.identity))?;
        #[cfg(target_os = "linux")]
        if needs_broker {
            super::model_gateway::limits::Scope::new(login.as_ref().ok_or_else(invalid)?)?
                .admit(self, task, now)?;
        }
        if let Some(pin) = required {
            if proof_key(&login.as_ref().ok_or_else(invalid)?.identity)? != pin {
                return Err(invalid());
            }
        }
        if let Some(Login {
            identity,
            witness,
            slot: location,
            ceiling,
        }) = login
        {
            scopes.retain(|s| {
                Some(s.as_str()) == explicit || origins.contains(s) || applies(s, &identity.account)
            });
            MANAGED_CLAIM.with(|slot| {
                slot.replace(Some(Pin {
                    dispatch: dispatch.into(),
                    identity,
                    witness,
                    slot: location,
                    ceiling,
                }))
            });
        }
        Ok(())
    }
}
