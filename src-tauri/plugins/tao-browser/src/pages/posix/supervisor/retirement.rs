//! Keep a failed launch quarantined without discarding the only evidence
//! that a replacement signed host can use to recover the profile.
use super::*;

struct Shutdown {
    page_lease: bool,
    admitted: bool,
    closed_census: bool,
    protocol_ok: bool,
    evidence: bool,
    denied: bool,
    status: Option<i32>,
}

impl Shutdown {
    // Exit 78 is never success. The existing exception additionally needs
    // independently verified removal before the profile can be released.
    fn closed_teardown(&self) -> bool {
        self.status == Some(78)
            && self.page_lease
            && self.admitted
            && !self.denied
            && self.evidence
            && self.closed_census
    }

    fn keep_proof(&self, macos: bool) -> bool {
        // macOS must not reclaim an owner marker without the original
        // execution proof. Linux has an independent orphan census.
        macos
            && self.page_lease
            && !self.closed_teardown()
            && (!self.protocol_ok || self.denied || self.status != Some(0))
    }
}

impl Prepared {
    pub(super) fn finish(
        mut self,
        state: &State,
        child: Option<Child>,
        mut guard: Option<system::Guard>,
        result: io::Result<()>,
    ) -> io::Result<()> {
        if result.is_err() {
            state.failed.store(true, Ordering::Release);
        }
        // Revoke forwarding before signalling the process tree. Even a
        // failed admission must drain the exact launch before releasing data.
        #[cfg(target_os = "macos")]
        drop(self.diagnostic_relay.take());
        let boundary = guard.as_mut().map(system::Guard::finish).transpose();
        let denied = self
            .mandatory
            .take()
            .is_some_and(|relay| relay.denied_origin());
        let exit = child
            .map(|mut child| system::reap(&mut child, result.is_ok(), END))
            .transpose();
        let status = exit.as_ref().ok().copied().flatten().flatten();
        let evidence = boundary.as_ref().ok().cloned().flatten();
        let admitted = state.verified.load(Ordering::Acquire);
        let decision = Shutdown {
            page_lease: self.handed_off && !self.diagnostic,
            admitted,
            closed_census: state.closed_census.load(Ordering::Acquire),
            protocol_ok: result.is_ok() && boundary.is_ok(),
            evidence: evidence.is_some(),
            denied,
            status,
        };
        let retirement = if exit.is_err() || system::verify_retired(&self.runtime.base).is_err() {
            Err(io::Error::other("browser-engine-not-retired"))
        } else {
            self.runtime
                .after_reap(decision.keep_proof(cfg!(target_os = "macos")))
        };
        let retired = matches!(retirement, Ok(true));
        if !retired {
            self.context.quarantine();
        }
        // A private Linux exit proof requires a reaped child, a separate
        // process census and authenticated removal. It is not a shutdown.
        #[cfg(target_os = "linux")]
        if retired && exit.as_ref().is_ok_and(Option::is_some) {
            self.context.private_engine_reaped();
        }
        let release = retired && decision.closed_teardown();
        let verdict = (|| {
            result?;
            retirement?;
            boundary?;
            if denied {
                return Err(io::Error::other("browser-unexpected-egress"));
            }
            if exit? != Some(Some(0)) {
                return Err(io::Error::other("browser-abnormal-exit"));
            }
            Ok(())
        })();
        self.observation.finish(
            self.diagnostic,
            admitted,
            verdict.as_ref().err(),
            status,
            retired,
            evidence,
        )?;
        state.retired.store(release, Ordering::Release);
        verdict
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_failed_apple_page_leases_defer_removal_and_never_report_release() {
        let mut exit = Shutdown {
            page_lease: true,
            admitted: true,
            closed_census: false,
            protocol_ok: true,
            evidence: true,
            denied: false,
            status: Some(0),
        };
        assert!(!exit.keep_proof(true));
        assert!(!exit.closed_teardown());
        for status in [Some(2), Some(78), None, Some(0)] {
            exit.status = status;
            exit.protocol_ok = status != Some(0);
            assert!(exit.keep_proof(true));
            assert!(!exit.keep_proof(false));
            assert!(!exit.closed_teardown());
            exit.admitted = false;
            assert!(exit.keep_proof(true));
            exit.page_lease = false;
            assert!(!exit.keep_proof(true));
            exit.page_lease = true;
            exit.admitted = true;
        }
        exit.status = Some(78);
        exit.closed_census = true;
        assert!(exit.closed_teardown());
        assert!(!exit.keep_proof(true));
        exit.admitted = false;
        assert!(!exit.closed_teardown());
        assert!(exit.keep_proof(true));
        exit.admitted = true;
        exit.evidence = false;
        assert!(!exit.closed_teardown());
        assert!(exit.keep_proof(true));
        exit.evidence = true;
        exit.denied = true;
        assert!(!exit.closed_teardown());
        assert!(exit.keep_proof(true));
    }
}
