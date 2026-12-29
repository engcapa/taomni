//! Keep both audiences under the original registry lock from validation
//! through audit commit. Neither credentials nor file contents are returned.
use super::{DEFAULT_LEASE_TTL_MS, OrchestrationError, ProxyLease, ProxyLeaseRegistry};
use crate::orchestration::{
    contract::PrincipalRole, delegate_authority::AUDIENCE, provider_private::unavailable,
};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, sync::MutexGuard};

type Result<T> = std::result::Result<T, OrchestrationError>;

pub(in crate::orchestration) struct Issuance<'a> {
    pub subject: &'a str,
    pub role: PrincipalRole,
    pub run: &'a str,
    pub dispatch: &'a str,
    pub epoch: u64,
    pub generation: &'a str,
    pub instance: &'a str,
    pub cli: [u8; 32],
    pub delegate: Option<[u8; 32]>,
    pub expires: i64,
}

pub(in crate::orchestration) struct Extension<'a> {
    locked: MutexGuard<'a, HashMap<String, ProxyLease>>,
    dispatch: &'a str,
    previous: i64,
    until: i64,
}

impl ProxyLeaseRegistry {
    pub(in crate::orchestration) fn prepare_extension<'a>(
        &'a self,
        issued: &Issuance<'a>,
        now: i64,
        until: i64,
    ) -> Result<Extension<'a>> {
        if issued.epoch == 0
            || issued.expires <= now
            || until <= issued.expires
            || until
                > now
                    .checked_add(DEFAULT_LEASE_TTL_MS)
                    .ok_or_else(unavailable)?
            || !matches!(
                issued.role,
                PrincipalRole::Coordinator | PrincipalRole::Worker
            )
            || issued.delegate.is_some() && issued.role != PrincipalRole::Coordinator
        {
            return Err(unavailable());
        }
        let locked = self.current_issuance(issued, now)?;
        Ok(Extension {
            locked,
            dispatch: issued.dispatch,
            previous: issued.expires,
            until,
        })
    }
    // Validation alone cannot extend either authority or rotate a token.
    #[cfg(target_os = "linux")]
    pub(in crate::orchestration) fn verify_issuance(
        &self,
        issued: &Issuance<'_>,
        now: i64,
    ) -> Result<()> {
        self.current_issuance(issued, now).map(drop)
    }

    fn current_issuance(
        &self,
        issued: &Issuance<'_>,
        now: i64,
    ) -> Result<MutexGuard<'_, HashMap<String, ProxyLease>>> {
        if issued.epoch == 0
            || issued.expires <= now
            || !matches!(
                issued.role,
                PrincipalRole::Coordinator | PrincipalRole::Worker
            )
            || issued.delegate.is_some() && issued.role != PrincipalRole::Coordinator
        {
            return Err(unavailable());
        }
        let locked = self.leases.lock().map_err(|_| unavailable())?;
        let (mut cli, mut child) = (false, false);
        for lease in locked
            .values()
            .filter(|l| !l.revoked && l.dispatch_id.as_deref() == Some(issued.dispatch))
        {
            if lease.instance_id != issued.instance
                || lease.profile_generation != issued.generation
                || lease.run_id.as_deref() != Some(issued.run)
                || lease.epoch != issued.epoch
                || lease.principal != issued.subject
                || lease.role != issued.role
                || lease.expires_at_ms != issued.expires
            {
                return Err(unavailable());
            }
            let mut hash = Sha256::new();
            hash.update(lease.token.as_bytes());
            hash.update(b"\n");
            let digest: [u8; 32] = hash.finalize().into();
            match lease.audience.as_str() {
                "cli" if !cli && digest == issued.cli => cli = true,
                AUDIENCE if !child && issued.delegate == Some(digest) => child = true,
                _ => return Err(unavailable()),
            }
        }
        if !cli || child != issued.delegate.is_some() {
            return Err(unavailable());
        }
        Ok(locked)
    }
}

impl Extension<'_> {
    // A delayed commit must not revive an expired issuance. No fallible
    // operation can separate the changes to the two audience records.
    pub(in crate::orchestration) fn publish(mut self, now: i64) -> Result<i64> {
        if now >= self.previous {
            return Err(unavailable());
        }
        for lease in self
            .locked
            .values_mut()
            .filter(|l| !l.revoked && l.dispatch_id.as_deref() == Some(self.dispatch))
        {
            lease.expires_at_ms = self.until;
        }
        Ok(self.until)
    }
}
