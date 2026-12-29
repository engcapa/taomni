//! Bounded, cancellable PR observation. Only a changed head, a closure
//! or provider throttling can affect a pre-existing watch.
use super::*;
use crate::orchestration::{
    automation_rt::PrPollSnapshot,
    pr_poll::{API, Api, Baseline},
};

fn unavailable() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::RuntimeUnavailable,
        true,
        "orch.error.prReadUnavailable",
    )
}

fn moved() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::PreviewStale, false, "orch.error.prHeadChanged")
}

fn live(stage: &Option<Session>, proof: &Binding) -> bool {
    stage.as_ref().is_some_and(|current| {
        matches!(current.stage, Stage::Running { .. })
            && current
                .binding
                .matches(&proof.target, proof.epoch, &proof.ticket)
    })
}

impl Active<'_> {
    pub(super) fn check(&self, owner: &OrchestrationService, route: &Route) -> Result<()> {
        let store = owner.store_guard()?;
        let _authority = owner.authority_guard(COMMAND, self.binding.epoch)?;
        let slot = self.engine.session.lock().map_err(|_| stale())?;
        if !live(&slot, &self.binding) {
            return Err(stale());
        }
        self.binding.current(&store, &route.choice, now_ms())?;
        route.check()
    }

    pub(super) async fn read(
        &mut self,
        owner: &OrchestrationService,
        route: Arc<Route>,
        credential: Credential,
        #[cfg(test)] fixture: Option<(&reqwest::Client, &str)>,
        #[cfg(not(test))] _fixture: Option<()>,
    ) -> Result<Value> {
        self.check(owner, &route)?;
        credential.check(&self.binding)?;
        let (client, base) = (&route.client, API);
        #[cfg(test)]
        let (client, base) = if let Some((client, base)) = fixture {
            if !base.starts_with("http://127.0.0.1:") || credential.token.is_some() {
                return Err(stale());
            }
            (client, base)
        } else {
            (client, base)
        };
        let api = Api {
            manual: true,
            feedback: self.binding.feedback,
            client,
            base,
            token: credential.token.as_ref().map(|v| v.as_str()),
        };
        let watch = Watch {
            key: self.binding.link.key.clone(),
            repo: self.binding.target.repo_id.clone(),
            number: self.binding.target.pr_number,
            head: self.binding.link.head.clone(),
            cursor: None,
            revision: self.binding.link.revision,
            baseline: Baseline::default(),
        };
        let poll = tokio::time::timeout(Duration::from_secs(45), api.poll(&watch));
        tokio::pin!(poll);
        let (sample, baseline) = loop {
            tokio::select! {
                biased;
                _=&mut self.stop=>return Err(stale()),
                result=&mut poll=>break result.map_err(|_|unavailable())?,
                _=tokio::time::sleep(Duration::from_millis(200))=>self.check(owner,&route)?,
            }
        };
        if base == API {
            Credential::resolve(owner)?.check(&self.binding)?;
        }
        self.finish(owner, Arc::clone(&route), sample, baseline)
    }

    pub(super) fn invalidate(&self, owner: &OrchestrationService, route: &Route) -> Result<()> {
        let proof = &self.binding;
        // Invalidate pending revision plans and the old local observation.
        // The regular poll remains responsible for cursor movement, wakes,
        // terminal notifications and creation of any replacement plan.
        owner.commit_then(
            |s| {
                let _authority = owner.authority_guard(COMMAND, proof.epoch)?;
                let slot = self.engine.session.lock().map_err(|_| stale())?;
                if !live(&slot, proof) {
                    return Err(stale());
                }
                let now = now_ms();
                proof.current(s, &route.choice, now)?;
                route.while_current(|| {
                    s.supersede_pr_revision(&proof.link.key, now)?;
                    let changed = s
                        .conn
                        .execute(
                            "UPDATE pr_watches SET updated_at_ms=MAX(updated_at_ms+1,?1)
                         WHERE pr_key=?2 AND updated_at_ms=?3 AND paused=0 AND terminated=0",
                            params![now, proof.link.key, proof.link.revision],
                        )
                        .map_err(|_| stale())?;
                    if changed != 1 {
                        return Err(stale());
                    }
                    Ok(())
                })?
            },
            |()| {
                owner
                    .pr_reports
                    .0
                    .lock()
                    .map_err(|_| stale())?
                    .remove(&proof.link.key);
                Ok(())
            },
        )
    }

    pub(super) fn finish(
        &self,
        owner: &OrchestrationService,
        route: Arc<Route>,
        sample: PrPollSnapshot,
        baseline: Baseline,
    ) -> Result<Value> {
        let proof = &self.binding;
        if let Some(delay) = sample.rate_limit_retry_after_ms {
            // GitHub backoff applies across all watches, even when this
            // PR was paused or its target changed during the request.
            let mut store = owner.store_guard()?;
            let _authority = owner.authority_guard(COMMAND, proof.epoch)?;
            let now = now_ms();
            store.atomic(|s| record_backoff(s, now.saturating_add(delay.max(30_000)), now))?;
            return Err(limited());
        }
        if sample.read_error.is_some() {
            return Err(unavailable());
        }
        if sample.head_oid != proof.link.head || sample.merged_or_closed.is_some() {
            self.invalidate(owner, &route)?;
            return Err(moved());
        }
        let summary = baseline.snapshot.ok_or_else(unavailable)?;
        if proof.feedback != summary.feedback.is_some()
            || baseline.checks.as_ref() != Some(&summary.hash)
            || sample.check_event_head_oid != sample.head_oid
        {
            return Err(unavailable());
        }
        let store = owner.store_guard()?;
        let _authority = owner.authority_guard(COMMAND, proof.epoch)?;
        let mut slot = self.engine.session.lock().map_err(|_| stale())?;
        if !live(&slot, proof) {
            return Err(stale());
        }
        let now = now_ms();
        proof.current(&store, &route.choice, now)?;
        let outcome = Outcome {
            log: None,
            item: Item {
                epoch: proof.epoch,
                head: proof.link.head.clone(),
                at: now,
                revision: proof.link.revision,
                ticket: proof.ticket.clone(),
                summary,
            },
            expires: now
                + if sample.checks_pending {
                    30_000
                } else {
                    MAX_AGE
                },
            route: Arc::clone(&route),
        };
        route.while_current(|| {
            let body = outcome.page(proof, None, now)?;
            slot.as_mut().ok_or_else(stale)?.stage = Stage::Available(outcome);
            Ok(body)
        })?
    }
}
