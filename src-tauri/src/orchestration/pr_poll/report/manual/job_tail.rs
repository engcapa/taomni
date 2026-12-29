//! Read a bounded diagnostic tail from one matching GitHub Actions job.
//! Each attempt consumes its own review. No downloaded bytes are retained
//! by the session or enclosed in ordinary PR pages.
use super::*;

mod source;
mod tail;
#[cfg(test)]
mod tests;
mod transfer;

pub(in crate::orchestration::pr_poll::report) use source::{Source, descriptor};

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Command {
    Review { check: String },
    Dismiss { review: String },
    Read { review: String, confirmed: bool },
    Progress { review: String },
}

fn unavailable() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::RuntimeUnavailable,
        true,
        "orch.error.prJobUnavailable",
    )
}

#[derive(Clone)]
pub(super) struct Approval {
    id: String,
    check: String,
    source: Source,
    conclusion: &'static str,
    expires: i64,
    until: Instant,
}

pub(super) struct Progress {
    grant: String,
    expires: i64,
    counter: Mutex<(&'static str, usize, Option<usize>)>,
}

impl Progress {
    fn change(&self, phase: &'static str, received: usize, total: Option<usize>) -> Result<()> {
        let mut item = self.counter.lock().map_err(|_| stale())?;
        if received < item.1
            || total.is_some_and(|n| received > n || n > tail::LIMIT)
            || item.2.is_some() && item.2 != total
        {
            return Err(stale());
        }
        *item = (phase, received, total);
        Ok(())
    }
}

struct Reading<'a> {
    active: Active<'a>,
    saved: Option<Outcome>,
    approval: Approval,
    progress: Arc<Progress>,
}

fn available<'a>(
    state: &'a mut Option<Session>,
    target: &Target,
    ticket: &str,
    epoch: u64,
    store: &OrchestrationStore,
    credential: &Credential,
    now: i64,
) -> Result<(&'a Binding, &'a mut Outcome)> {
    let Some(Session {
        binding,
        stage: Stage::Available(view),
    }) = state.as_mut()
    else {
        return Err(stale());
    };
    if !binding.matches(target, epoch, ticket)
        || now < view.item.at
        || now >= view.expires
        || view.item.ticket != ticket
        || view.item.head != binding.link.head
        || view.item.revision != binding.link.revision
    {
        return Err(stale());
    }
    credential.check(binding)?;
    binding.current(store, &view.route.choice, now)?;
    view.route.check()?;
    Ok((binding, view))
}

impl Engine {
    fn log_review(
        &self,
        owner: &OrchestrationService,
        target: &Target,
        ticket: &str,
        epoch: u64,
        check: &str,
        credential: &Credential,
    ) -> Result<Value> {
        if !source::canonical(check) {
            return Err(stale());
        }
        let store = owner.store_guard()?;
        let _authority = owner.authority_guard(COMMAND, epoch)?;
        let mut state = self.session.lock().map_err(|_| stale())?;
        let now = now_ms();
        let (binding, view) =
            available(&mut state, target, ticket, epoch, &store, credential, now)?;
        let (source, conclusion) = view.item.summary.job(check).ok_or_else(stale)?;
        let expires = view.expires.min(now + 60_000);
        let id = uuid::Uuid::new_v4().to_string();
        let proof = json!({"status":"logReview","target":target,"ticket":ticket,"head":binding.link.head,
            "check":check,"job":source,"review":id,"expiresAtMs":expires,"maxBytes":tail::LIMIT,
            "route":view.route.choice,"authenticated":binding.auth.is_some()});
        view.log = Some(Approval {
            id,
            source,
            check: check.into(),
            conclusion,
            expires,
            until: Instant::now() + Duration::from_millis((expires - now) as u64),
        });
        Ok(proof)
    }

    fn log_dismiss(
        &self,
        owner: &OrchestrationService,
        target: &Target,
        ticket: &str,
        epoch: u64,
        review: &str,
    ) -> Result<Value> {
        let _authority = owner.authority_guard(COMMAND, epoch)?;
        let mut slot = self.session.lock().map_err(|_| stale())?;
        let Some(Session {
            binding,
            stage: Stage::Available(view),
        }) = slot.as_mut()
        else {
            return Err(stale());
        };
        if !binding.matches(target, epoch, ticket)
            || !view.log.as_ref().is_some_and(|v| v.id == review)
        {
            return Err(stale());
        }
        view.log = None;
        Ok(json!({"status":"dismissed","review":review,"ticket":ticket,"target":target}))
    }

    fn log_begin(
        &self,
        owner: &OrchestrationService,
        target: &Target,
        ticket: &str,
        epoch: u64,
        review: &str,
        credential: &Credential,
    ) -> Result<Reading<'_>> {
        let store = owner.store_guard()?;
        let _authority = owner.authority_guard(COMMAND, epoch)?;
        let mut slot = self.session.lock().map_err(|_| stale())?;
        let now = now_ms();
        let (binding, view) = available(&mut slot, target, ticket, epoch, &store, credential, now)?;
        let approval = view.log.as_ref().ok_or_else(stale)?;
        if approval.id != review
            || now >= approval.expires
            || Instant::now() >= approval.until
            || view.item.summary.job(&approval.check)
                != Some((approval.source.clone(), approval.conclusion))
        {
            return Err(stale());
        }
        let binding = binding.clone();
        let approval = view.log.take().ok_or_else(stale)?;
        let progress = Arc::new(Progress {
            grant: review.into(),
            expires: view.expires,
            counter: Mutex::new(("connecting", 0, None)),
        });
        let (cancel, stop) = oneshot::channel();
        let stage = &mut slot.as_mut().ok_or_else(stale)?.stage;
        let Stage::Available(saved) = std::mem::replace(
            stage,
            Stage::Running {
                _stop: cancel,
                log: Some(progress.clone()),
            },
        ) else {
            return Err(stale());
        };
        Ok(Reading {
            active: Active {
                engine: self,
                binding,
                stop,
            },
            saved: Some(saved),
            approval,
            progress,
        })
    }

    fn log_progress(
        &self,
        owner: &OrchestrationService,
        target: &Target,
        ticket: &str,
        epoch: u64,
        review: &str,
    ) -> Result<Value> {
        let _authority = owner.authority_guard(COMMAND, epoch)?;
        let slot = self.session.lock().map_err(|_| stale())?;
        let Some(Session {
            binding,
            stage: Stage::Running { log: Some(log), .. },
        }) = slot.as_ref()
        else {
            return Err(stale());
        };
        if !binding.matches(target, epoch, ticket) || log.grant != review || now_ms() >= log.expires
        {
            return Err(stale());
        }
        let (phase, received, total) = *log.counter.lock().map_err(|_| stale())?;
        Ok(
            json!({"status":"progress","target":target,"ticket":ticket,"review":review,"phase":phase,
            "received":received,"total":total}),
        )
    }

    pub(super) async fn log_request(
        &self,
        owner: &Arc<OrchestrationService>,
        target: &Target,
        epoch: u64,
        ticket: String,
        command: Command,
    ) -> Result<Value> {
        match command {
            Command::Review { check } => self.log_review(
                owner,
                target,
                &ticket,
                epoch,
                &check,
                &Credential::resolve(owner)?,
            ),
            Command::Dismiss { review } => self.log_dismiss(owner, target, &ticket, epoch, &review),
            Command::Progress { review } => {
                self.log_progress(owner, target, &ticket, epoch, &review)
            }
            Command::Read { review, confirmed } => {
                if !confirmed {
                    return Err(stale());
                }
                let _network = self.network.try_lock().map_err(|_| busy())?;
                let credential = Credential::resolve(owner)?;
                let mut reading =
                    self.log_begin(owner, target, &ticket, epoch, &review, &credential)?;
                let route = reading
                    .saved
                    .as_ref()
                    .ok_or_else(stale)?
                    .route
                    .choice
                    .clone();
                let host = owner.clone();
                let connection = tokio::task::spawn_blocking(move || route.download(&host))
                    .await
                    .map_err(|_| unavailable())??;
                let report = reading
                    .receive(owner, &connection, credential, None)
                    .await?;
                self.expire(Arc::downgrade(owner), ticket);
                Ok(report)
            }
        }
    }
}
