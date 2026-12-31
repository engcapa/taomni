//! Only the managed supervisor may extend its own live attempt. No public
//! renewal IPC, new authority, restarted session or renewable user decision.
use super::{
    billing_admission,
    contract::{OrchestrationError, PrincipalRole},
    delegate_authority, grant_lineage,
    ipc::{DEFAULT_LEASE_TTL_MS, ProxyLease, renewal::Issuance},
    launch_admission,
    provider_private::unavailable,
    scheduler::ClaimedDispatch,
    service::OrchestrationService,
    store::{OrchestrationStore, now_ms},
    supervisor::OrchestrationSupervisor,
    supervisor_lease::PublishedLease,
};
use rusqlite::{OptionalExtension, params};
use std::time::Instant;

#[cfg(all(test, target_os = "linux"))]
pub(super) mod hosted;
#[cfg(unix)]
pub(super) mod source;
mod sweep;
#[cfg(all(test, unix))]
mod tests;

const LEAD: i64 = 60_000;
type Result<T> = std::result::Result<T, OrchestrationError>;

#[derive(Clone)]
pub(super) struct Owner {
    claim: ClaimedDispatch,
    role: PrincipalRole,
    agent: String,
    subject: String,
    grant: String,
    scope: String,
    vault: u64,
    expires: i64,
    issued: i64,
    started: Instant,
    billing: Option<billing_admission::Pin>,
}

pub(super) fn publish(
    supervisor: &OrchestrationSupervisor,
    claim: &ClaimedDispatch,
    lease: &ProxyLease,
    agent: &str,
    scope: &str,
) -> Result<PublishedLease> {
    // Capture the live grant before entering the short authority guard.
    // The writer always precedes that guard, never the reverse.
    let owner = if supervisor.managed {
        Some(Owner::capture(
            &supervisor.service,
            claim,
            lease,
            agent,
            scope,
            billing_admission::renewal_pin()?,
            now_ms(),
        )?)
    } else {
        None
    };
    launch_admission::issue(|| {
        let mut file = delegate_authority::publish(supervisor, lease, agent, scope)?;
        file.owner = owner;
        Ok(file)
    })
}

impl Owner {
    fn capture(
        host: &OrchestrationService,
        claim: &ClaimedDispatch,
        lease: &ProxyLease,
        agent: &str,
        scope: &str,
        billing: Option<billing_admission::Pin>,
        now: i64,
    ) -> Result<Self> {
        let role = match lease.role {
            PrincipalRole::Worker => "worker",
            PrincipalRole::Coordinator => "coordinator",
            _ => return Err(unavailable()),
        };
        let subject = format!("{role}:{}", claim.task_id);
        if lease.principal != subject
            || lease.audience != "cli"
            || lease.revoked
            || lease.profile_generation != host.generation()
            || lease.instance_id != host.instance_id()
            || lease.run_id.as_deref() != Some(claim.run_id.as_str())
            || lease.dispatch_id.as_deref() != Some(claim.dispatch_id.as_str())
            || i64::try_from(lease.epoch) != Ok(claim.epoch)
            || lease.expires_at_ms <= now
        {
            return Err(unavailable());
        }
        let store = host.store_guard()?;
        let grant =
            grant_lineage::dispatch_binding(&store, &claim.run_id, &claim.dispatch_id, now)?;
        let issued = lease
            .expires_at_ms
            .checked_sub(DEFAULT_LEASE_TTL_MS)
            .ok_or_else(unavailable)?;
        if now < issued {
            return Err(unavailable());
        }
        Ok(Self {
            claim: claim.clone(),
            role: lease.role,
            agent: agent.into(),
            subject,
            grant,
            scope: scope.into(),
            vault: host.vault_epoch(),
            expires: lease.expires_at_ms,
            issued: now,
            started: Instant::now(),
            billing,
        })
    }

    fn time(&self, wall: i64) -> i64 {
        // Moving the wall clock back cannot grant a fresh five minutes.
        self.issued
            .saturating_add(i64::try_from(self.started.elapsed().as_millis()).unwrap_or(i64::MAX))
            .max(wall)
    }

    fn update_deadline(&mut self, expires: i64) {
        // Re-anchor to at least the start of this authorization window.
        // Reversing an earlier forward clock change cannot suspend the sweep.
        self.issued = self
            .time(now_ms())
            .max(expires.saturating_sub(DEFAULT_LEASE_TTL_MS));
        self.started = Instant::now();
        self.expires = expires;
    }

    fn due(&self, wall: i64) -> bool {
        self.time(wall) >= self.expires.saturating_sub(LEAD)
    }

    // Idle workers receive fresh leases on an explicit wake. A stale
    // renewal cannot affect another owner, a new epoch or a stopped row.
    fn active(&self, store: &OrchestrationStore) -> Result<bool> {
        let c = &self.claim;
        store
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM dispatches d JOIN tasks t ON t.id=d.task_id
             JOIN runs r ON r.id=t.run_id WHERE d.id=?1 AND d.task_id=?2 AND t.run_id=?3
             AND d.attempt_seq=?4 AND d.epoch=?5 AND d.slot_held=1 AND d.state='active'
             AND t.active_dispatch_id=d.id AND d.fenced_at IS NULL AND r.state='active'
             AND t.state IN ('running','waiting_input'))",
                params![c.dispatch_id, c.task_id, c.run_id, c.attempt_seq, c.epoch],
                |r| r.get(0),
            )
            .map_err(|_| unavailable())
    }

    fn until(&self, store: &OrchestrationStore, now: i64) -> Result<i64> {
        let c = &self.claim;
        if self.expires <= now
            || self.grant != grant_lineage::dispatch_binding(store, &c.run_id, &c.dispatch_id, now)?
        {
            return Err(unavailable());
        }
        let limit:i64=store.conn.query_row(
            "SELECT g.expires_at FROM dispatches d JOIN tasks t ON t.id=d.task_id
             JOIN grants g ON g.id=d.grant_set_id AND g.dispatch_id=d.id AND g.run_id=t.run_id
             WHERE d.id=?1 AND d.agent_id=?2 AND t.agent_id=d.agent_id
             AND t.role||':'||t.id=?3 AND t.requested_scope_json=?4
             AND NOT EXISTS(SELECT 1 FROM worktrees WHERE owner_dispatch_id=d.id AND quarantined!=0)",
            params![c.dispatch_id,self.agent,self.subject,self.scope],|r|r.get(0)
        ).optional().map_err(|_|unavailable())?.ok_or_else(unavailable)?;
        Ok(now
            .checked_add(DEFAULT_LEASE_TTL_MS)
            .ok_or_else(unavailable)?
            .min(limit))
    }

    // Reattaching the same read-only transport neither creates a lease nor
    // extends its deadline. Require the original live grant and Vault epoch.
    #[cfg(target_os = "linux")]
    pub(super) fn reconnect(
        &self,
        host: &OrchestrationService,
        store: &OrchestrationStore,
        claim: &ClaimedDispatch,
        path: &std::path::Path,
        epoch: u64,
    ) -> Result<i64> {
        use sha2::{Digest, Sha256};
        let now = self.time(now_ms());
        if &self.claim != claim
            || self.agent != "acp-v2"
            || self.role != PrincipalRole::Worker
            || self.vault != epoch
            || self.vault != host.vault_epoch()
            || host.is_vault_locked()
            || !self.active(store)?
            || self.until(store, now)? <= now
            || self.due(now)
            || self.billing.is_some()
        {
            return Err(unavailable());
        }
        let (principal, registered, expiry) = host.leases.current_worker(
            host.generation(),
            host.instance_id(),
            &claim.dispatch_id,
            u64::try_from(claim.epoch).map_err(|_| unavailable())?,
            now,
        )?;
        let token = super::worker_authority::lease_token(path)?;
        let digest: [u8; 32] = Sha256::digest(token.trim().as_bytes()).into();
        if digest != registered
            || token.strip_suffix('\n') != Some(token.trim())
            || principal.subject != self.subject
            || principal.run_id.as_deref() != Some(claim.run_id.as_str())
            || expiry != self.expires
        {
            return Err(unavailable());
        }
        Ok(now)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn resident_vault(&self) -> u64 {
        self.vault
    }

    #[cfg(target_os = "linux")]
    pub(super) fn with_resident_login<T>(&self, check: impl FnOnce() -> T) -> T {
        billing_admission::with_renewal_pin(self.billing.clone(), check)
    }

    // A saved permission is valid only for the same active stored grant,
    // principal, original physical credentials and current logon epoch.
    #[cfg(target_os = "linux")]
    pub(super) fn resident_permission(
        &self,
        host: &OrchestrationService,
        s: &OrchestrationStore,
        claim: &ClaimedDispatch,
        agent: &str,
        file: &PublishedLease,
    ) -> Result<(i64, [u8; 32], Option<[u8; 32]>)> {
        let now = self.time(now_ms());
        if &self.claim != claim
            || self.agent != agent
            || self.vault != host.vault_epoch()
            || !host.is_primary_writer()
            || host.is_vault_locked()
            || host.generation() != s.generation()
            || !self.active(s)?
            || self.until(s, now)? <= now
        {
            return Err(unavailable());
        }
        let provider = if let Some(provider) =
            crate::orchestration::provider_label::owner_provider(agent)
            && s.reviewed_owner_model(provider, Some(&claim.run_id), Some(&claim.dispatch_id))?
        {
            provider.to_owned()
        } else {
            crate::orchestration::usage_ledger::canonical_provider_instance(agent)
        };
        if matches!(
            provider.as_str(),
            "codex" | "claude-code" | "google-gemini" | "deepseek"
        ) {
            s.verify_resident_login(
                &provider,
                &claim.dispatch_id,
                claim.epoch,
                self.billing.as_ref(),
                now,
            )?;
        } else {
            // ACP has no common credential-file contract. A resident
            // receiver cannot adopt a login or a billing slot mid-turn.
            s.check_billing_pin(&claim.dispatch_id, None)?;
            let has_slot: bool = s
                .conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM settings WHERE key='provider.slot.v1.'||?1)",
                    [&claim.dispatch_id],
                    |r| r.get(0),
                )
                .map_err(|_| unavailable())?;
            if self.billing.is_some() || has_slot {
                return Err(unavailable());
            }
        }
        let original = file.original(&claim.dispatch_id)?;
        let issued = Issuance {
            subject: &self.subject,
            role: self.role,
            run: &claim.run_id,
            dispatch: &claim.dispatch_id,
            epoch: u64::try_from(claim.epoch).map_err(|_| unavailable())?,
            generation: host.generation(),
            instance: host.instance_id(),
            cli: original.cli,
            delegate: original.delegate,
            expires: self.expires,
        };
        let current = self.time(now_ms());
        if self.until(s, current)? <= current {
            return Err(unavailable());
        }
        host.leases.verify_issuance(&issued, current)?;
        Ok((current, original.cli, original.delegate))
    }

    fn extend(
        &self,
        host: &OrchestrationService,
        file: &PublishedLease,
        wall: i64,
        alive: impl Fn() -> bool,
    ) -> Result<Option<i64>> {
        if !self.due(wall) {
            return Ok(None);
        }
        let c = &self.claim;
        let mut authority = None;
        let mut files = None;
        host.commit_then(
            |s| {
                if !self.active(s)? {
                    return Ok(None);
                }
                let current = wall.max(now_ms());
                let now = self.time(current);
                // Never use a wall clock rollback to lengthen the next TTL.
                let until = self.until(s, now)?.min(
                    current
                        .checked_add(DEFAULT_LEASE_TTL_MS)
                        .ok_or_else(unavailable)?,
                );
                if until <= self.expires {
                    return Ok(None);
                }
                authority = Some(host.authority_guard(launch_admission::COMMAND, self.vault)?);
                let original = file.original(&c.dispatch_id)?;
                let issued = Issuance {
                    subject: &self.subject,
                    role: self.role,
                    run: &c.run_id,
                    dispatch: &c.dispatch_id,
                    epoch: u64::try_from(c.epoch).map_err(|_| unavailable())?,
                    generation: host.generation(),
                    instance: host.instance_id(),
                    cli: original.cli,
                    delegate: original.delegate,
                    expires: self.expires,
                };
                files = Some(original);
                if !alive() {
                    return Ok(None);
                }
                let pending = host.leases.prepare_extension(&issued, now, until)?;
                s.append_event(
                    Some(&c.run_id),
                    &c.dispatch_id,
                    c.epoch,
                    "dispatch.lease_extension_authorized",
                    &serde_json::json!({"epoch":c.epoch,"previousExpiresAtMs":self.expires,
                    "authorizedUntilMs":until,"delegate":issued.delegate.is_some()}),
                    now,
                )
                .map_err(|_| unavailable())?;
                Ok(Some(pending))
            },
            |pending| {
                // All admission, publication and registry guards are still held.
                // Audit failure or a slow commit must never extend the live grant.
                let Some(pending) = pending else {
                    return Ok(None);
                };
                if !alive() {
                    return Err(unavailable());
                }
                pending.publish(self.time(wall.max(now_ms()))).map(Some)
            },
        )
    }
}
