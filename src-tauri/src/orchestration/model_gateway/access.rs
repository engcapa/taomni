//! A model request never extends a dispatch lease, changes account or
//! inherits a newer epoch. Checking the current lease is not sufficient on
//! its own. The lineage, active slot and mounted identity must also match.
use super::{
    Bound, OrchestrationService, Result, denied, now_ms, reserved_slot,
    review::{Challenge, Permit},
    route::Choice,
};
use crate::orchestration::{
    authority, domain_auth,
    effects::EffectIntent,
    grant_lineage,
    policy::SensitivityLabel,
    provider_accounts, provider_home,
    scheduler::{store_err, store_msg_err},
    store::OrchestrationStore,
    worker_authority::{budget, lease_token},
};
use rusqlite::params;
use serde_json::json;
use std::sync::Arc;

#[derive(PartialEq, Eq, Clone)]
pub(super) struct Access {
    pub epoch: i64,
    pub gemini_input: Option<super::gemini::Input>,
    pub account: String,
    pub limits: super::limits::Scope,
    pub ceiling: Option<crate::orchestration::billing_ceiling::Ceiling>,
    grant: String,
    witness: String,
    reservation: String,
}

impl Bound {
    pub(super) fn owner(&self) -> Result<Arc<OrchestrationService>> {
        let service = self.service.upgrade().ok_or_else(denied)?;
        if self.stop.is_cancelled()
            || !service.is_primary_writer()
            || service.is_vault_locked()
            || service.vault_epoch() != self.epoch
        {
            return Err(denied());
        }
        Ok(service)
    }

    pub(super) fn access(&self, store: &OrchestrationStore) -> Result<Access> {
        let service = self.owner()?;
        if !store.approved_model_plan(&self.task)? {
            return Err(denied());
        }
        let raw: String = store
            .conn
            .query_row(
                "SELECT spec_json FROM tasks WHERE id=?1 AND agent_id=?2",
                [&self.task, self.manifest.agent()],
                |row| row.get(0),
            )
            .map_err(|_| denied())?;
        let spec: serde_json::Value = serde_json::from_str(&raw).map_err(|_| denied())?;
        let now = now_ms();
        let principal = service.leases.verify(
            lease_token(&self.lease)?.trim(),
            service.generation(),
            service.instance_id(),
            "cli",
            None,
            now,
        )?;
        let caller = authority::resolve_bound_caller(store, &principal)?;
        if caller.dispatch_id != self.dispatch
            || caller.task_id != self.task
            || caller.run_id != self.run
        {
            return Err(denied());
        }
        let epoch = i64::try_from(principal.epoch.ok_or_else(denied)?).map_err(|_| denied())?;
        let (grant, _) = domain_auth::resolve_caller_grant_and_root(
            store,
            &principal,
            "model.request",
            None,
            self.epoch,
            false,
            now,
        )?;
        if grant.actions.len() != 2
            || !grant.actions.contains("worktree:read")
            || grant
                .permitted_labels
                .iter()
                .any(|l| *l > SensitivityLabel::Internal)
        {
            return Err(denied());
        }
        grant.authorize(
            "model.request",
            &[SensitivityLabel::Public, SensitivityLabel::Internal],
            self.manifest.destination(),
            self.epoch,
            now,
            None,
        )?;
        let grant = grant_lineage::dispatch_binding(store, &self.run, &self.dispatch, now)?;
        let profile = service.data_dir().ok_or_else(denied)?;
        let login = provider_accounts::login_for(
            store,
            profile,
            self.manifest.provider(),
            Some(&self.dispatch),
            now,
        )?
        .ok_or_else(denied)?;
        if !reserved_slot(login.slot.as_deref())
            || provider_home::current_billing_identity(
                profile,
                &self.dispatch,
                self.manifest.provider(),
                service.generation(),
                now,
            )?
            .as_ref()
                != Some(&login.identity)
        {
            return Err(denied());
        }
        let turn = if epoch == 1 {
            "turn-1".to_owned()
        } else {
            format!("resume-{epoch}")
        };
        let ceiling = self.manifest.ceiling(&login.identity)?;
        if ceiling != login.ceiling {
            return Err(denied());
        }
        if let Some(bound) = &ceiling {
            store.verify_model_ceiling(
                &self.dispatch,
                epoch,
                &login.identity,
                bound,
                &login.witness,
            )?;
        }
        let required = if spec["turnMode"] == "strict" {
            let bound = ceiling
                .as_ref()
                .filter(|c| c.fits(&spec))
                .ok_or_else(denied)?;
            Some(bound.total_nano_usd.parse::<u128>().map_err(|_| denied())?)
        } else {
            None
        };
        let reservation = budget(store, &self.dispatch, &turn, now, required)?;
        Ok(Access {
            gemini_input: if self.manifest.owner_turn() {
                Some(super::gemini::objective(self, store, epoch)?)
            } else {
                None
            },
            epoch,
            grant,
            limits: super::limits::Scope::new(&login)?,
            account: login.identity.account_alias(service.generation()),
            witness: login.witness,
            ceiling,
            reservation,
        })
    }

    pub(super) fn current(&self) -> Result<Access> {
        let owner = self.owner()?;
        let store = owner.store_guard()?;
        self.access(&store)
    }
}

pub(super) fn check_count(store: &OrchestrationStore, state: &Bound) -> Result<()> {
    if state.manifest.owner_turn() && !super::gemini::in_foreground(store, state)? {
        return Err(denied());
    }

    let (total, unresolved): (u32, u32) = store
        .conn
        .query_row(
            "SELECT count(*),count(*) FILTER (WHERE state IN ('prepared','dispatched','unknown'))
         FROM effects WHERE task_id=?1 AND kind='model.request'",
            [&state.task],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|e| store_err("count approved model requests", e))?;
    if unresolved != 0 || total >= state.manifest.max_requests {
        return Err(denied());
    }
    Ok(())
}

enum Restriction<'a> {
    Limited(&'a super::limits::signal::Signal),
    Unavailable(super::limits::unavailable::Outage),
}

/// Write the send intent before opening the upstream connection. If the peer
/// drops out, the process crashes or cancellation wins, the operation must
/// remain reconcilable and cannot be replayed as an unseen request.
pub(super) struct Receipt {
    owner: Arc<OrchestrationService>,
    id: String,
    done: bool,
    binding: super::measurement::Binding,
    limits: super::limits::Scope,
}

impl Receipt {
    pub(super) fn issue(challenge: &Challenge, permit: &Permit) -> Result<Self> {
        let state = &challenge.state;
        let access = &challenge.access;
        let binding = super::measurement::Binding::new(challenge)?;
        let id = challenge.operation.as_str();
        let digest = challenge.review.as_str();
        let owner = state.owner()?;
        permit.route.check()?;
        let binding = owner.commit_admitted(super::COMMAND, state.epoch, |store| {
            if &state.access(store)? != access || Choice::saved(store)? != challenge.default_route {
                return Err(denied());
            }
            check_count(store, state)?;
            let now = now_ms();
            if challenge.abort.is_cancelled() || now >= challenge.expires {
                return Err(denied());
            }
            access
                .limits
                .consume(store, &owner, &challenge.stamp, id, now)?;
            permit.route.choice.save(store, now)?;
            store.prepare_effect(
                "desktop:main",
                "model.approve_once.v1",
                &EffectIntent {
                    operation_id: id.into(),
                    request_id: digest.into(),
                    run_id: state.run.clone(),
                    task_id: state.task.clone(),
                    dispatch_id: state.dispatch.clone(),
                    kind: "model.request".into(),
                    target_ref: state.manifest.model.clone(),
                },
                now,
            )?;
            store.mark_effect_dispatched(id, now)?;
            store
                .append_event(
                    Some(&state.run),
                    &state.dispatch,
                    access.epoch,
                    "model.dispatched",
                    &json!({"operationId":id}),
                    now,
                )
                .map_err(|e| store_msg_err(&e))?;
            Ok(binding.at_dispatch(store, &state.manifest.model, now))
        })?;
        Ok(Self {
            owner,
            id: id.into(),
            done: false,
            binding,
            limits: access.limits.clone(),
        })
    }

    pub(super) fn attach(&mut self, reading: super::measurement::Reading) -> Result<()> {
        self.binding.accept(reading)
    }

    pub(super) fn finalize(&mut self, status: &str) -> Result<()> {
        self.finish(status, None).map(|_| ())
    }
    pub(super) fn limited(&mut self, signal: &super::limits::signal::Signal) -> Result<String> {
        self.finish("failed", Some(Restriction::Limited(signal)))?
            .ok_or_else(denied)
    }

    pub(super) fn unavailable(&mut self, response: &reqwest::Response) -> Result<bool> {
        let Some(issue) =
            self.limits
                .outage(response.status().as_u16(), response.headers(), now_ms())
        else {
            return Ok(false);
        };
        self.finish("unknown", Some(Restriction::Unavailable(issue)))?;
        Ok(true)
    }
    pub(super) fn classify(&self, revision: &str, kind: super::limits::signal::Kind) -> Result<()> {
        self.owner
            .commit(|store| self.limits.classify(store, revision, kind, now_ms()))
    }
    pub(super) fn google_details(
        &self,
        revision: &str,
        details: Option<super::limits::google::Details>,
    ) -> Result<()> {
        self.owner
            .commit(|s| self.limits.google_details(s, revision, details, now_ms()))
    }

    fn finish(&mut self, status: &str, limit: Option<Restriction<'_>>) -> Result<Option<String>> {
        if self.done || !matches!(status, "unknown" | "failed" | "confirmed") {
            return Err(denied());
        }
        let now = now_ms();
        let revision=self.owner.commit(|store|{
            let changed=store.conn.execute(
                "UPDATE effects SET state=?1,updated_at=?2 WHERE operation_id=?3 AND kind='model.request' AND state='dispatched'",
                params![status,now,self.id],
            ).map_err(|e|store_err("reconcile model delivery",e))?;
            if changed!=1{return Err(denied());}
            // Publish usage and successful delivery together. A duplicate
            // provider response cannot be attached to a new effect.
            if status == "confirmed" {
                self.binding.record(store,&self.id)?;
            }
            store.conn.execute("UPDATE audit_log SET result=?1 WHERE operation_id=?2",params![status,self.id])
                .map_err(|e|store_err("record model audit result",e))?;
            store.append_event(None,&self.id,1,"model.receipt",&json!({"operationId":self.id,"status":status}),now)
                .map_err(|e|store_msg_err(&e))?;
            match limit {
                Some(Restriction::Limited(signal)) if status == "failed" =>
                    self.limits.observe(store, &self.id, signal).map(Some),
                Some(Restriction::Unavailable(outage)) if status == "unknown" => {
                    self.limits.unavailable(store, outage)?;
                    Ok(None)
                }
                Some(_) => Err(denied()),
                None => {
                    self.limits.finish(store, &self.id, status == "confirmed", now)?;
                    Ok(None)
                }
            }
        })?;
        self.done = true;
        Ok(revision)
    }
}

impl Drop for Receipt {
    fn drop(&mut self) {
        if !self.done {
            let _ = self.finalize("unknown");
        }
    }
}
