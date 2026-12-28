//! Profile-local, window-owned cancellation for usage import. Cancellation never
//! needs the SQLite writer lock, including between durable scan batches.

use super::contract::{AuthenticatedPrincipal, ErrorCode, OrchestrationError};
use super::domain_auth::is_desktop_human;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub(super) struct ScanJobs {
    active: Mutex<Option<ActiveScan>>,
}

struct ActiveScan {
    owner: (String, String),
    request_id: String,
    cancel: Arc<AtomicBool>,
}

pub(super) struct ScanGuard<'a> {
    jobs: &'a ScanJobs,
    cancel: Arc<AtomicBool>,
}

pub(super) fn verify_owner(principal: &AuthenticatedPrincipal) -> Result<(), OrchestrationError> {
    if !is_desktop_human(principal) || principal.audience != "taomni.orchestration.desktop" {
        return Err(OrchestrationError::new(
            ErrorCode::Unauthorized,
            false,
            "orch.error.roleDenied",
        ));
    }
    Ok(())
}

fn busy() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::Conflict, true, "orch.error.requestInFlight")
}

impl ScanJobs {
    pub(super) fn begin(
        &self,
        principal: &AuthenticatedPrincipal,
        request_id: &str,
    ) -> Result<ScanGuard<'_>, OrchestrationError> {
        verify_owner(principal)?;
        let mut active = self.active.lock().map_err(|_| busy())?;
        if active.is_some() {
            return Err(busy());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        *active = Some(ActiveScan {
            owner: (principal.subject.clone(), principal.channel.clone()),
            request_id: request_id.to_owned(),
            cancel: cancel.clone(),
        });
        Ok(ScanGuard { jobs: self, cancel })
    }

    pub(super) fn cancel(
        &self,
        principal: &AuthenticatedPrincipal,
        request_id: &str,
    ) -> Result<bool, OrchestrationError> {
        verify_owner(principal)?;
        let active = self.active.lock().map_err(|_| busy())?;
        let Some(job) = active.as_ref().filter(|job| job.request_id == request_id) else {
            return Ok(false);
        };
        if job.owner.0 != principal.subject || job.owner.1 != principal.channel {
            return Err(OrchestrationError::new(
                ErrorCode::Unauthorized,
                false,
                "orch.error.roleDenied",
            ));
        }
        job.cancel.store(true, Ordering::Release);
        Ok(true)
    }

    pub(super) fn active_for(
        &self,
        actor: &AuthenticatedPrincipal,
        id: &str,
    ) -> Result<Option<bool>, OrchestrationError> {
        verify_owner(actor)?;
        let active = self.active.lock().map_err(|_| busy())?;
        Ok(active
            .as_ref()
            .filter(|job| {
                job.owner.0 == actor.subject && job.owner.1 == actor.channel && job.request_id == id
            })
            .map(|job| job.cancel.load(Ordering::Acquire)))
    }

    pub(super) fn cancel_all(&self) {
        if let Ok(active) = self.active.lock() {
            if let Some(job) = active.as_ref() {
                job.cancel.store(true, Ordering::Release);
            }
        }
    }
}

impl ScanGuard<'_> {
    pub(super) fn token(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }
}

impl Drop for ScanGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut active) = self.jobs.active.lock() {
            if active
                .as_ref()
                .is_some_and(|job| Arc::ptr_eq(&job.cancel, &self.cancel))
            {
                active.take();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestration::contract::{ORCHESTRATION_PROTOCOL_V1, OrchestrationRequest};
    use crate::orchestration::service::OrchestrationService;
    use serde_json::json;

    #[test]
    fn cancel_is_window_owned_and_does_not_wait_for_scan_writer() {
        let svc = OrchestrationService::open_in_memory("gen-scan-job").unwrap();
        let owner = AuthenticatedPrincipal::desktop_human("main", 1);
        let other = AuthenticatedPrincipal::desktop_human("detached", 1);
        let job = svc.scan_jobs.begin(&owner, "scan-1").unwrap();
        let token = job.token();
        assert!(svc.scan_jobs.begin(&other, "scan-2").is_err());
        // Hold the actual writer lock while calling the public dispatch path.
        // Acquiring it during cancellation would deadlock this test.
        svc.with_store(|_| {
            let cancel = |principal: &AuthenticatedPrincipal, scan_id: &str| {
                svc.execute(
                    principal,
                    OrchestrationRequest {
                        protocol: ORCHESTRATION_PROTOCOL_V1.into(),
                        request_id: "cancel-1".into(),
                        command: "usage.scan_cancel".into(),
                        params: json!({"scanRequestId": scan_id}),
                    },
                )
            };
            assert_eq!(
                cancel(&other, "scan-1").error.unwrap().code,
                ErrorCode::Unauthorized
            );
            assert_eq!(
                cancel(&owner, "wrong").result.unwrap()["cancelRequested"],
                false
            );
            assert!(!token.load(Ordering::Acquire));
            let response = cancel(&owner, "scan-1");
            assert!(response.ok);
            assert!(response.seq.is_none());
            assert_eq!(response.result.unwrap()["cancelRequested"], true);
            assert!(token.load(Ordering::Acquire));
            Ok(())
        })
        .unwrap();
        drop(job);
        assert!(!svc.scan_jobs.cancel(&owner, "scan-1").unwrap());
        let next = svc.scan_jobs.begin(&owner, "scan-2").unwrap();
        assert!(!next.token().load(Ordering::Acquire));
        svc.shutdown();
        assert!(next.token().load(Ordering::Acquire));
    }
}
