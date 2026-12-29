//! Bind both GitHub resources before and after reading a private byte
//! range. The second origin receives only a range and its own short URL.
use super::*;
use crate::orchestration::pr_poll::{API, Api, Failure};
use reqwest::header::{ACCEPT_ENCODING, LOCATION, RANGE};

type Observe<T> = std::result::Result<T, Failure>;

async fn verify(api: &Api<'_>, binding: &Binding, selected: &Approval) -> Observe<()> {
    let root = format!("/repos/{}", binding.target.repo_id);
    let pr = api
        .get(&format!("{root}/pulls/{}", binding.target.pr_number))
        .await?;
    let head = pr
        .pointer("/head/sha")
        .and_then(Value::as_str)
        .filter(|s| oid(s))
        .ok_or(Failure::Read)?;
    if head != binding.link.head || pr["merged"] == true || pr["state"] == "closed" {
        return Err(Failure::HeadMoved(head.into()));
    }
    if pr["state"] != "open" || pr["number"].as_i64() != Some(binding.target.pr_number) {
        return Err(Failure::Read);
    }
    let job = api
        .get(&format!("{root}/actions/jobs/{}", selected.source.job_id))
        .await?;
    if !selected.job_matches(binding, &job) {
        return Err(Failure::Read);
    }
    Ok(())
}

async fn fetch(
    api: &Api<'_>,
    binding: &Binding,
    selected: &Approval,
    progress: &Progress,
) -> Observe<Value> {
    verify(api, binding, selected).await?;
    let path = format!(
        "/repos/{}/actions/jobs/{}/logs",
        binding.target.repo_id, selected.source.job_id
    );
    let redirect = api.response(&path).await?;
    if redirect.status() != reqwest::StatusCode::FOUND
        || redirect.headers().get_all(LOCATION).iter().count() != 1
    {
        return Err(Failure::Read);
    }
    let link = redirect
        .headers()
        .get(LOCATION)
        .and_then(|h| h.to_str().ok())
        .ok_or(Failure::Read)?;
    let url = source::link(link, api.token).map_err(|_| Failure::Read)?;
    #[cfg(test)]
    let url = if api.base != API {
        if api.token.is_some()
            || !api.base.starts_with("http://127.0.0.1:")
            || url.as_str() != "https://fixture.blob.core.windows.net/log?signed=fixture"
        {
            return Err(Failure::Read);
        }
        reqwest::Url::parse(&format!("{}/fixture-log", api.base)).map_err(|_| Failure::Read)?
    } else {
        url
    };
    drop(redirect);
    let response = api
        .client
        .get(url)
        .header(RANGE, format!("bytes=-{}", tail::LIMIT))
        .header(ACCEPT_ENCODING, "identity")
        .send()
        .await
        .map_err(|_| Failure::Read)?;
    let report = tail::receive(response, progress, api.token)
        .await
        .map_err(|_| Failure::Read)?;
    verify(api, binding, selected).await?;
    Ok(report)
}

impl Reading<'_> {
    fn check(&self, owner: &OrchestrationService, route: &Route) -> Result<()> {
        let old = self.saved.as_ref().ok_or_else(stale)?;
        if now_ms() >= old.expires || route.choice != old.route.choice {
            return Err(stale());
        }
        old.route.check()?;
        self.active.check(owner, route)
    }

    pub(super) async fn receive(
        &mut self,
        owner: &OrchestrationService,
        route: &Route,
        credential: Credential,
        #[cfg(test)] fixture: Option<(&reqwest::Client, &str)>,
        #[cfg(not(test))] _fixture: Option<()>,
    ) -> Result<Value> {
        self.check(owner, route)?;
        let proof = self.active.binding.clone();
        let progress = self.progress.clone();
        let selected = self.approval.clone();
        credential.check(&proof)?;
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
            feedback: false,
            client,
            base,
            token: credential.token.as_ref().map(|s| s.as_str()),
        };
        let read = tokio::time::timeout(
            Duration::from_secs(30),
            fetch(&api, &proof, &selected, &progress),
        );
        tokio::pin!(read);
        let result = loop {
            tokio::select! {
                biased;
                _=&mut self.active.stop=>return Err(stale()),
                result=&mut read=>break result.map_err(|_|unavailable())?,
                _=tokio::time::sleep(Duration::from_millis(150))=>self.check(owner,route)?,
            }
        };
        if base == API {
            Credential::resolve(owner)?.check(&proof)?;
        }
        let report = match result {
            Err(Failure::Throttle(delay)) => {
                let mut store = owner.store_guard()?;
                let _authority = owner.authority_guard(COMMAND, proof.epoch)?;
                let now = now_ms();
                store.atomic(|s| record_backoff(s, now.saturating_add(delay.max(30_000)), now))?;
                return Err(limited());
            }
            Err(Failure::HeadMoved(_)) => {
                self.active.invalidate(owner, route)?;
                return Err(OrchestrationError::new(
                    ErrorCode::PreviewStale,
                    false,
                    "orch.error.prHeadChanged",
                ));
            }
            Err(Failure::Read) => return Err(unavailable()),
            Ok(report) => report,
        };
        self.publish(owner, route, report)
    }

    pub(super) fn publish(
        &mut self,
        owner: &OrchestrationService,
        route: &Route,
        report: Value,
    ) -> Result<Value> {
        self.check(owner, route)?;
        let proof = &self.active.binding;
        let selected = &self.approval;
        let store = owner.store_guard()?;
        let _authority = owner.authority_guard(COMMAND, proof.epoch)?;
        let mut slot = self.active.engine.session.lock().map_err(|_| stale())?;
        let s = slot.as_mut().ok_or_else(stale)?;
        if !s.binding.matches(&proof.target, proof.epoch, &proof.ticket)
            || !matches!(&s.stage,Stage::Running{log:Some(progress),..} if Arc::ptr_eq(progress,&self.progress))
        {
            return Err(stale());
        }
        let saved = self.saved.take().ok_or_else(stale)?;
        let now = now_ms();
        proof.current(&store, &route.choice, now)?;
        if now >= saved.expires
            || saved.item.ticket != proof.ticket
            || saved.item.head != proof.link.head
            || saved.item.summary.job(&selected.check)
                != Some((selected.source.clone(), selected.conclusion))
        {
            return Err(stale());
        }
        let (phase, received, total) = *self.progress.counter.lock().map_err(|_| stale())?;
        if phase != "verifying"
            || received == 0
            || total != Some(received)
            || report["received"] != received
        {
            return Err(stale());
        }
        // Both routes resolve from the same setting. Check the captured
        // version from the original review before guarding final delivery.
        saved.route.check()?;
        route.while_current(|| {
            let value = json!({
                "status": "log", "target": proof.target, "head": proof.link.head,
                "ticket": proof.ticket, "review": selected.id, "check": selected.check,
                "job": selected.source, "expiresAtMs": saved.expires, "tail": report,
            });
            s.stage = Stage::Available(saved);
            value
        })
    }
}
