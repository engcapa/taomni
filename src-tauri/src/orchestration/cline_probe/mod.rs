//! Independent, owner-initiated ACP readiness for a single Cline release.
//! No catalog entry, PTY grant or successful check confers model execution.
use super::{
    contract::{
        AuthenticatedPrincipal, ErrorCode, OrchestrationError, OrchestrationRequest,
        OrchestrationResponse,
    },
    service::OrchestrationService,
};

pub(super) const AUTHORITY: &str = "platform.cline_acp_v1";

fn denied() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::ScopeDenied, false, "orch.error.clineProbeDenied")
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod linux;

#[derive(Default)]
pub(super) struct Manager {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    inner: linux::Controller,
}

impl Manager {
    pub(super) fn unsubscribe(&self, id: &str) {
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        self.inner.revoke(Some(id));
        #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
        let _ = id;
    }

    pub(super) fn revoke(&self) {
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        self.inner.revoke(None);
    }
}

pub(super) fn execute(
    service: &OrchestrationService,
    principal: &AuthenticatedPrincipal,
    request: OrchestrationRequest,
    epoch: u64,
) -> OrchestrationResponse {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    let result = linux::execute(service, principal, &request, epoch);
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    let result = {
        let _ = (service, principal, epoch);
        Err(denied())
    };
    match result {
        Ok((seq, value)) => OrchestrationResponse::success(request.request_id, seq, value, None),
        Err(error) => OrchestrationResponse::failure(request.request_id, error, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::{contract::ORCHESTRATION_PROTOCOL_V1, store::now_ms};
    use serde_json::json;

    #[test]
    fn r1196_ordinary_probe_stays_read_only_while_cline_has_an_unlocked_epoch() {
        let service = OrchestrationService::open_in_memory("test").unwrap();
        let mut request = OrchestrationRequest {
            command: "platform.probe".into(),
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            params: json!({}),
            request_id: "check".into(),
        };
        assert_eq!(request.authority_key(), "platform.probe");
        service.on_vault_locked(now_ms()).unwrap();
        assert!(
            service
                .capture_request_epoch(request.authority_key())
                .is_ok()
        );
        request.params = json!({"clineAcp":null});
        assert_eq!(request.authority_key(), AUTHORITY);
        assert!(
            service
                .capture_request_epoch(request.authority_key())
                .is_err()
        );
        request.command = "agent.catalog".into();
        assert_eq!(request.authority_key(), "agent.catalog");
    }

    #[test]
    fn r1196_in_memory_service_cannot_use_an_owner_probe_or_gain_a_catalog_entry() {
        let service = OrchestrationService::open_in_memory("test").unwrap();
        let actor = AuthenticatedPrincipal::desktop_human("main", now_ms());
        let snapshot = service.subscribe("main").unwrap();
        assert!(
            !snapshot
                .capabilities
                .iter()
                .any(|s| s == "provider.clineAcpProbe")
        );
        let result = service.execute(&actor, OrchestrationRequest {
            command:"platform.probe".into(),
            protocol:ORCHESTRATION_PROTOCOL_V1.into(),
            params:json!({"clineAcp":{"action":"review"},"generation":"test",
                "operationId":uuid::Uuid::new_v4().to_string(),"subscriptionId":snapshot.subscription_id}),
            request_id:"check".into(),
        });
        assert!(!result.ok);
        let catalog = crate::orchestration::adapters::agent_catalog();
        assert_eq!(catalog.len(), 42);
        let row = catalog.iter().find(|item| item.id == "cline").unwrap();
        assert_eq!((row.tier, row.transport), ("tier3", "pty"));
        assert_eq!(
            row.execution_boundary,
            crate::orchestration::adapters::AgentExecutionBoundary::NotDispatchable
        );
    }
}
