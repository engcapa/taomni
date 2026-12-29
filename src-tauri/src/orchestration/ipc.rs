//! Local IPC transport, proxy leases, discovery files, and peer credential checks (§3.3 / TASK-06).

use super::billing_receipts::batch::inbox::receive;
use super::contract::{
    AuthenticatedPrincipal, ErrorCode, HandshakeRequest, OrchestrationError, OrchestrationRequest,
    OrchestrationResponse, PrincipalRole,
};
use super::service::OrchestrationService;
use super::store::now_ms;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

#[path = "lease_renewal/registry.rs"]
pub(super) mod renewal;

pub const DEFAULT_LEASE_TTL_MS: i64 = 5 * 60 * 1000;
pub const MAX_IPC_FRAME_BYTES: usize = 1024 * 1024;

/// Compatibility only. The private transport and the current lease still
/// authenticate the peer independently of this public build identifier.
pub(crate) fn cli_pairing() -> String {
    use sha2::{Digest, Sha256};
    let wire =
        include_str!("../../../contracts/orchestration.v1.schema.json").replace("\r\n", "\n");
    format!(
        "pair:{}:{}",
        env!("CARGO_PKG_VERSION"),
        hex::encode(Sha256::digest(wire.as_bytes()))
    )
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProxyLease {
    pub token: String,
    pub principal: String,
    pub role: PrincipalRole,
    pub profile_generation: String,
    pub instance_id: String,
    pub run_id: Option<String>,
    pub dispatch_id: Option<String>,
    pub epoch: u64,
    pub audience: String,
    pub expires_at_ms: i64,
    pub revoked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveryRecord {
    pub cli_pairing: String,
    pub protocol: String,
    pub generation: String,
    pub instance_id: String,
    pub endpoint: String,
    pub transport: String,
}

#[path = "cli_receipts.rs"]
mod receipts;

#[derive(Default)]
pub struct ProxyLeaseRegistry {
    receipts: receipts::Receipts,
    leases: Mutex<HashMap<String, ProxyLease>>,
}

impl ProxyLeaseRegistry {
    pub fn issue(
        &self,
        principal: impl Into<String>,
        role: PrincipalRole,
        profile_generation: impl Into<String>,
        instance_id: impl Into<String>,
        run_id: Option<String>,
        dispatch_id: Option<String>,
        epoch: u64,
        audience: impl Into<String>,
        now: i64,
    ) -> Result<ProxyLease, OrchestrationError> {
        // CLI / worker leases can never self-claim Human authority (§3.3).
        if role == PrincipalRole::Human {
            return Err(OrchestrationError::new(
                ErrorCode::Unauthorized,
                false,
                "orch.error.cliCannotClaimHuman",
            ));
        }
        let token = format!("lease-{}", Uuid::new_v4().simple());
        let lease = ProxyLease {
            token: token.clone(),
            principal: principal.into(),
            role,
            profile_generation: profile_generation.into(),
            instance_id: instance_id.into(),
            run_id,
            dispatch_id,
            epoch,
            audience: audience.into(),
            expires_at_ms: now
                .checked_add(DEFAULT_LEASE_TTL_MS)
                .ok_or_else(super::provider_private::unavailable)?,
            revoked: false,
        };
        self.leases
            .lock()
            .expect("lease registry poisoned")
            .insert(token, lease.clone());
        Ok(lease)
    }

    /// Mint a new purpose-bound credential with exactly the source's
    /// dispatch, epoch, expiry and owner. No second use of the CLI secret.
    pub(super) fn issue_delegate(
        &self,
        source: &ProxyLease,
        now: i64,
    ) -> Result<ProxyLease, OrchestrationError> {
        let mut guard = self.leases.lock().expect("lease registry poisoned");
        if guard.get(&source.token) != Some(source)
            || source.revoked
            || source.expires_at_ms <= now
            || source.role != PrincipalRole::Coordinator
            || source.audience != "cli"
            || source.dispatch_id.is_none()
            || source.run_id.is_none()
        {
            return Err(OrchestrationError::new(
                ErrorCode::Unauthorized,
                false,
                "orch.error.invalidLease",
            ));
        }
        let next = ProxyLease {
            token: format!("lease-{}", Uuid::new_v4().simple()),
            audience: super::delegate_authority::AUDIENCE.to_string(),
            ..source.clone()
        };
        guard.insert(next.token.clone(), next.clone());
        Ok(next)
    }

    pub fn verify(
        &self,
        token: &str,
        expected_generation: &str,
        expected_instance_id: &str,
        expected_audience: &str,
        min_epoch: Option<u64>,
        now: i64,
    ) -> Result<AuthenticatedPrincipal, OrchestrationError> {
        let guard = self.leases.lock().expect("lease registry poisoned");
        let Some(lease) = guard.get(token) else {
            return Err(OrchestrationError::new(
                ErrorCode::Unauthorized,
                false,
                "orch.error.invalidLease",
            ));
        };
        if lease.revoked {
            return Err(OrchestrationError::new(
                ErrorCode::Unauthorized,
                false,
                "orch.error.leaseRevoked",
            ));
        }
        if now >= lease.expires_at_ms {
            return Err(OrchestrationError::new(
                ErrorCode::Expired,
                false,
                "orch.error.leaseExpired",
            ));
        }
        if lease.profile_generation != expected_generation
            || lease.instance_id != expected_instance_id
        {
            return Err(OrchestrationError::new(
                ErrorCode::ProfileChanged,
                false,
                "orch.error.profileMismatch",
            ));
        }
        if lease.audience != expected_audience {
            return Err(OrchestrationError::new(
                ErrorCode::Unauthorized,
                false,
                "orch.error.wrongAudience",
            ));
        }
        if let Some(min_ep) = min_epoch {
            if lease.epoch < min_ep {
                return Err(OrchestrationError::new(
                    ErrorCode::StaleRevision,
                    false,
                    "orch.error.staleEpoch",
                ));
            }
        }
        Ok(AuthenticatedPrincipal {
            subject: lease.principal.clone(),
            role: lease.role,
            channel: "local-ipc".to_string(),
            device_id: None,
            run_id: lease.run_id.clone(),
            dispatch_id: lease.dispatch_id.clone(),
            epoch: Some(lease.epoch),
            audience: lease.audience.clone(),
            authenticated_at_ms: now,
        })
    }

    /// Return only the principal and an in-memory identity for the one
    /// current CLI worker. A live SQL row alone is insufficient authority.
    pub(super) fn current_worker(
        &self,
        generation: &str,
        instance: &str,
        dispatch: &str,
        epoch: u64,
        now: i64,
    ) -> Result<(AuthenticatedPrincipal, [u8; 32], i64), OrchestrationError> {
        use sha2::Digest;
        let denied = || {
            OrchestrationError::new(
                ErrorCode::ScopeDenied,
                false,
                "orch.error.sessionBindingRequired",
            )
        };
        let (secret, expires) = {
            let guard = self.leases.lock().map_err(|_| denied())?;
            let mut matches = guard.values().filter(|lease| {
                lease.audience == "cli"
                    && !lease.revoked
                    && lease.role == PrincipalRole::Worker
                    && lease.epoch == epoch
                    && lease.expires_at_ms > now
                    && lease.dispatch_id.as_deref() == Some(dispatch)
                    && lease.profile_generation == generation
                    && lease.instance_id == instance
            });
            let active = matches.next().ok_or_else(denied)?;
            if matches.next().is_some() {
                return Err(denied());
            }
            (
                zeroize::Zeroizing::new(active.token.clone()),
                active.expires_at_ms,
            )
        };
        let principal = self.verify(&secret, generation, instance, "cli", Some(epoch), now)?;
        Ok((
            principal,
            sha2::Sha256::digest(secret.as_bytes()).into(),
            expires,
        ))
    }

    pub fn revoke_all(&self) -> usize {
        let mut guard = self.leases.lock().expect("lease registry poisoned");
        let mut count = 0;
        for lease in guard.values_mut() {
            if !lease.revoked {
                lease.revoked = true;
                count += 1;
            }
        }
        count
    }

    /// Revoke only the exact dispatch/run/epoch admitted to this attempt.
    /// A delayed old-actor failure must not revoke a replacement's lease.
    pub(crate) fn revoke_for_dispatch_epoch(
        &self,
        dispatch_id: &str,
        run_id: &str,
        epoch: u64,
    ) -> usize {
        let mut guard = self.leases.lock().expect("lease registry poisoned");
        let mut count = 0;
        for lease in guard.values_mut() {
            if !lease.revoked
                && lease.dispatch_id.as_deref() == Some(dispatch_id)
                && lease.run_id.as_deref() == Some(run_id)
                && lease.epoch == epoch
            {
                lease.revoked = true;
                count += 1;
            }
        }
        count
    }

    pub fn revoke_for_dispatch(&self, dispatch_id: &str) -> usize {
        let mut guard = self.leases.lock().expect("lease registry poisoned");
        let mut count = 0;
        for lease in guard.values_mut() {
            if lease.dispatch_id.as_deref() == Some(dispatch_id) && !lease.revoked {
                lease.revoked = true;
                count += 1;
            }
        }
        count
    }
}

#[cfg(target_os = "linux")]
pub fn verify_unix_peer_uid(
    stream: &std::os::unix::net::UnixStream,
) -> Result<(), OrchestrationError> {
    use std::os::unix::io::AsRawFd;
    let mut cred = libc::ucred {
        pid: 0,
        uid: u32::MAX,
        gid: u32::MAX,
    };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: valid unix domain socket fd and ucred buffer.
    let rc = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut len,
        )
    };
    if rc != 0 {
        return Err(OrchestrationError::new(
            ErrorCode::Unauthorized,
            false,
            "orch.error.peerCredFailed",
        ));
    }
    // SAFETY: geteuid is always safe.
    let my_uid = unsafe { libc::geteuid() };
    if cred.uid != my_uid {
        return Err(OrchestrationError::new(
            ErrorCode::Unauthorized,
            false,
            "orch.error.crossUserPeerDenied",
        ));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn verify_unix_peer_uid(
    stream: &std::os::unix::net::UnixStream,
) -> Result<(), OrchestrationError> {
    use std::os::unix::io::AsRawFd;
    let mut euid: libc::uid_t = u32::MAX;
    let mut egid: libc::gid_t = u32::MAX;
    // SAFETY: valid unix domain socket fd and output pointers.
    let rc = unsafe { libc::getpeereid(stream.as_raw_fd(), &mut euid, &mut egid) };
    if rc != 0 {
        return Err(OrchestrationError::new(
            ErrorCode::Unauthorized,
            false,
            "orch.error.peerCredFailed",
        ));
    }
    // SAFETY: geteuid is always safe.
    let my_uid = unsafe { libc::geteuid() };
    if euid != my_uid {
        return Err(OrchestrationError::new(
            ErrorCode::Unauthorized,
            false,
            "orch.error.crossUserPeerDenied",
        ));
    }
    Ok(())
}

pub(super) fn valid_cli_frame(frame: &Value) -> bool {
    use sha2::{Digest, Sha256};
    if frame.get("statementPickup").is_some() {
        return frame.as_object().is_some_and(|fields| fields.len() == 2)
            && frame["handshake"]["capabilities"] == json!([cli_pairing(), receive::PICKUP]);
    }
    if frame.get("statementDelivery").is_some() {
        return frame.as_object().is_some_and(|fields| fields.len() == 2)
            && frame["handshake"]["capabilities"] == json!([cli_pairing(), receive::AUDIENCE]);
    }
    if frame.get("receiptQuery").is_some() {
        return frame.get("request").is_none()
            && frame.get("proof").is_none()
            && frame.get("receiptVerifier").is_none();
    }
    let proof = &frame["proof"];
    let req = &frame["request"];
    let mut params = req["params"].clone();
    params.sort_all_objects();
    proof["requestId"] == req["requestId"]
        && proof["generation"] == frame["handshake"]["generation"]
        && proof["command"] == req["command"]
        && proof["argsHash"] == hex::encode(Sha256::digest(params.to_string()))
}

/// Handle a single decoded IPC JSON envelope against the service and lease registry.
pub fn handle_ipc_envelope(
    service: &Arc<OrchestrationService>,
    leases: &ProxyLeaseRegistry,
    envelope: &Value,
    expected_audience: &str,
) -> OrchestrationResponse {
    if envelope.get("statementDelivery").is_some()
        || envelope.get("statementPickup").is_some()
        || envelope["handshake"]["capabilities"]
            .as_array()
            .is_some_and(|items| {
                items
                    .iter()
                    .any(|value| value == receive::AUDIENCE || value == receive::PICKUP)
            })
    {
        return receive::deposit(service, envelope, expected_audience);
    }
    let req_id = envelope
        .pointer("/request/requestId")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    let hs: HandshakeRequest = match envelope
        .get("handshake")
        .cloned()
        .ok_or_else(|| "missing handshake".to_string())
        .and_then(|v| serde_json::from_value(v).map_err(|e| e.to_string()))
    {
        Ok(h) => h,
        Err(reason) => {
            return OrchestrationResponse::failure(
                req_id,
                OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidHandshake",
                )
                .with_details(json!({ "reason": reason })),
                None,
            );
        }
    };
    if let Err(err) = service.handshake(&hs) {
        return OrchestrationResponse::failure(req_id, err, None);
    }
    let delegate = hs
        .capabilities
        .iter()
        .any(|x| x == super::delegate_authority::AUDIENCE);
    if delegate
        && (expected_audience != "cli"
            || hs.capabilities.len() != 2
            || envelope.get("receiptQuery").is_some()
            || envelope.get("receiptVerifier").is_some())
    {
        return OrchestrationResponse::failure(
            req_id,
            OrchestrationError::new(ErrorCode::Unauthorized, false, "orch.error.wrongAudience"),
            None,
        );
    }
    if envelope.get("receiptQuery").is_some() {
        return leases
            .receipts
            .lookup(service, envelope, &hs, expected_audience);
    }
    let Some(token) = hs.lease_token.as_deref() else {
        return OrchestrationResponse::failure(
            req_id,
            OrchestrationError::new(ErrorCode::Unauthorized, false, "orch.error.missingLease"),
            None,
        );
    };
    if expected_audience == "cli" && !hs.capabilities.contains(&cli_pairing()) {
        return OrchestrationResponse::failure(
            req_id,
            OrchestrationError::new(ErrorCode::Conflict, false, "orch.error.cliVersionMismatch"),
            None,
        );
    }
    let req: OrchestrationRequest = match envelope
        .get("request")
        .cloned()
        .ok_or_else(|| "missing request".to_string())
        .and_then(|v| serde_json::from_value(v).map_err(|e| e.to_string()))
    {
        Ok(r) => r,
        Err(reason) => {
            return OrchestrationResponse::failure(
                req_id,
                OrchestrationError::new(
                    ErrorCode::InvalidInput,
                    false,
                    "orch.error.invalidRequest",
                )
                .with_details(json!({ "reason": reason })),
                None,
            );
        }
    };
    let captured_epoch = match service.capture_request_epoch(req.authority_key()) {
        Ok(epoch) => epoch,
        Err(err) => return OrchestrationResponse::failure(req_id, err, None),
    };
    let principal = match leases.verify(
        token,
        service.generation(),
        service.instance_id(),
        if delegate {
            super::delegate_authority::AUDIENCE
        } else {
            expected_audience
        },
        None,
        now_ms(),
    ) {
        Ok(p) => p,
        Err(err) => return OrchestrationResponse::failure(req_id, err, None),
    };
    let registration = if expected_audience == "cli" && envelope.get("receiptVerifier").is_some() {
        match leases
            .receipts
            .register(service, &principal, &req, envelope, captured_epoch)
        {
            Ok(digest) => Some(digest),
            Err(err) => return OrchestrationResponse::failure(req_id, err, None),
        }
    } else {
        None
    };
    let status = delegate
        && req.command == "domain.execute"
        && req.params["action"] == super::delegate_plan::STATUS;
    let response = service.execute_at_epoch(&principal, req, Ok(None), captured_epoch);
    // A successful read may have waited on the writer. Check the original
    // lease again before the private result leaves this transport.
    if status && response.ok {
        let still_authorized = leases
            .verify(
                token,
                service.generation(),
                service.instance_id(),
                super::delegate_authority::AUDIENCE,
                principal.epoch,
                now_ms(),
            )
            .is_ok_and(|live| {
                live.subject == principal.subject
                    && live.dispatch_id == principal.dispatch_id
                    && live.run_id == principal.run_id
                    && live.epoch == principal.epoch
                    && live.role == principal.role
            });
        if !still_authorized || service.is_vault_locked() || service.vault_epoch() != captured_epoch
        {
            return OrchestrationResponse::failure(
                req_id,
                OrchestrationError::new(
                    ErrorCode::ScopeDenied,
                    false,
                    "orch.error.delegateTaskRoleDenied",
                ),
                None,
            );
        }
    }
    if let Some(digest) = registration {
        leases.receipts.complete(&digest, &response);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r44_delayed_old_epoch_revoke_preserves_replacement_lease() {
        let reg = ProxyLeaseRegistry::default();
        let issue = |run: &str, epoch| {
            reg.issue(
                "worker",
                PrincipalRole::Worker,
                "g",
                "i",
                Some(run.into()),
                Some("dispatch".into()),
                epoch,
                "cli",
                1000,
            )
            .unwrap()
        };
        let old = issue("run", 7);
        let replacement = issue("run", 8);
        let other_run = issue("other", 7);
        assert_eq!(reg.revoke_for_dispatch_epoch("dispatch", "run", 7), 1);
        assert!(reg.verify(&old.token, "g", "i", "cli", None, 1001).is_err());
        assert!(
            reg.verify(&replacement.token, "g", "i", "cli", Some(8), 1001)
                .is_ok()
        );
        assert!(
            reg.verify(&other_run.token, "g", "i", "cli", Some(7), 1001)
                .is_ok()
        );
    }

    #[test]
    fn lease_rejects_human_claim_wrong_audience_stale_epoch_and_revocation() {
        let reg = ProxyLeaseRegistry::default();
        // Worker/CLI cannot issue human lease.
        let human_err = reg
            .issue(
                "cli",
                PrincipalRole::Human,
                "g1",
                "i1",
                None,
                None,
                1,
                "cli",
                1000,
            )
            .unwrap_err();
        assert_eq!(human_err.code, ErrorCode::Unauthorized);

        let lease = reg
            .issue(
                "worker-a",
                PrincipalRole::Worker,
                "g1",
                "i1",
                Some("run-1".into()),
                Some("disp-1".into()),
                2,
                "taomni.orchestration.cli",
                1_000,
            )
            .unwrap();
        // Wrong audience rejected.
        assert_eq!(
            reg.verify(&lease.token, "g1", "i1", "wrong.aud", None, 2_000)
                .unwrap_err()
                .code,
            ErrorCode::Unauthorized
        );
        // Wrong profile generation rejected.
        assert_eq!(
            reg.verify(
                &lease.token,
                "g2",
                "i1",
                "taomni.orchestration.cli",
                None,
                2_000
            )
            .unwrap_err()
            .code,
            ErrorCode::ProfileChanged
        );
        // Stale epoch rejected.
        assert_eq!(
            reg.verify(
                &lease.token,
                "g1",
                "i1",
                "taomni.orchestration.cli",
                Some(3),
                2_000
            )
            .unwrap_err()
            .code,
            ErrorCode::StaleRevision
        );
        // Expired lease rejected.
        assert_eq!(
            reg.verify(
                &lease.token,
                "g1",
                "i1",
                "taomni.orchestration.cli",
                None,
                1_000 + DEFAULT_LEASE_TTL_MS + 1
            )
            .unwrap_err()
            .code,
            ErrorCode::Expired
        );
        // Valid verification succeeds.
        let principal = reg
            .verify(
                &lease.token,
                "g1",
                "i1",
                "taomni.orchestration.cli",
                Some(2),
                2_000,
            )
            .unwrap();
        assert_eq!(principal.role, PrincipalRole::Worker);
        // Revocation invalidates immediately.
        assert_eq!(reg.revoke_for_dispatch("disp-1"), 1);
        assert_eq!(
            reg.verify(
                &lease.token,
                "g1",
                "i1",
                "taomni.orchestration.cli",
                None,
                2_100
            )
            .unwrap_err()
            .code,
            ErrorCode::Unauthorized
        );
    }

    #[test]
    fn handle_ipc_envelope_enforces_handshake_and_lease() {
        let svc = Arc::new(OrchestrationService::open_in_memory("gen-ipc").unwrap());
        let leases = ProxyLeaseRegistry::default();
        let lease = leases
            .issue(
                "coord-1",
                PrincipalRole::Coordinator,
                svc.generation(),
                svc.instance_id(),
                None,
                None,
                1,
                "cli",
                now_ms(),
            )
            .unwrap();
        let env = json!({
            "handshake": {
                "protocol": crate::orchestration::contract::ORCHESTRATION_PROTOCOL_V1,
                "capabilities": ["cli"],
                "generation": svc.generation(),
                "instanceId": svc.instance_id(),
                "leaseToken": lease.token
            },
            "request": {
                "protocol": crate::orchestration::contract::ORCHESTRATION_PROTOCOL_V1,
                "requestId": "req-ipc-1",
                "command": "run.create",
                "params": {
                    "projectId": "billing-api",
                    "baseRef": "main",
                    "objective": "IPC run",
                    "leadAgent": "Claude Code"
                }
            }
        });
        let incompatible = handle_ipc_envelope(&svc, &leases, &env, "cli");
        assert_eq!(
            incompatible.error.unwrap().message_key,
            "orch.error.cliVersionMismatch"
        );
        let mut env = env;
        env["handshake"]["capabilities"] = json!(["cli", cli_pairing()]);
        let resp = handle_ipc_envelope(&svc, &leases, &env, "cli");
        assert!(resp.ok);
    }
}
