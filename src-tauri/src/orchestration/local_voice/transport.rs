//! Only the authenticated, one-use loopback transport of Local Voice.
//! No provider routing, microphone, cleanup, vocabulary or text history.
use super::*;
use crate::orchestration::{executor::EphemeralSecretFilter, search_projection::restricted};
use std::sync::LazyLock;
use taomni_local_voice_api::{Reply, Transcript, finish_audio, read_reply, write_audio};
use taomni_plugin_stream::routed_tcp::{Endpoint, Route};

const DECODE_LIMIT: Duration = Duration::from_secs(90);

pub(super) fn projection(
    transcript: Transcript,
    model: &str,
    epoch: u64,
) -> Result<Zeroizing<String>> {
    static PRIVATE: LazyLock<regex::RegexSet> = LazyLock::new(|| {
        regex::RegexSet::new([
            r"(?i)[@＠<>＜＞]|://|\bwww\.|[\p{Cf}\p{Zl}\p{Zp}]",
            r"(?i)[a-z0-9_+=/-]{24}|密码|口令|验证码|密钥|令牌",
            r"(?i)\b(?:pass(?:word|code|phrase)|secret|credential|token|bearer)\b",
            r"(?i)\b(?:private|api|access)[ _-]?key\b",
        ])
        .expect("fixed private transcript rules")
    });
    let text = Zeroizing::new(transcript.text);
    if !transcript.final_text
        || transcript.provider != model
        || !input::model_id(model)
        || transcript.processing_ms > DECODE_LIMIT.as_millis() as u64
        || text.trim().is_empty()
        || text.len() > 4096
        || text.split('\n').count() > 32
        || text
            .lines()
            .any(|s| s.len() > 1024 || s.chars().filter(|c| c.is_numeric()).count() >= 6)
        || text.chars().any(|c| c.is_control() && c != '\n')
        || PRIVATE.is_match(&text)
        || restricted(&text, &EphemeralSecretFilter::new(epoch, vec![]))
    {
        return Err(denied());
    }
    Ok(text)
}

pub(super) fn receive(
    first: Reply,
    last: Reply,
    model: &str,
    epoch: u64,
) -> Result<Zeroizing<String>> {
    match (first, last) {
        (Reply::Transcript(transcript), Reply::Complete(Ok(()))) => {
            projection(transcript, model, epoch)
        }
        _ => Err(denied()),
    }
}

struct InFlight(Arc<PluginRegistry>, String);
impl Drop for InFlight {
    fn drop(&mut self) {
        self.0.cancel_request(SLUG, &self.1);
    }
}
struct Attempt<'a>(Option<&'a Job>);
impl Drop for Attempt<'_> {
    fn drop(&mut self) {
        if let Some(job) = self.0.take() {
            job.discard();
        }
    }
}

impl Job {
    async fn blocking<T: Send + 'static>(
        &self,
        task: impl FnOnce(Self) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let job = self.clone();
        tokio::task::spawn_blocking(move || task(job))
            .await
            .map_err(|_| denied())?
    }

    // Recheck even while an existing decoder is loading a large model.
    // The pending invocation has its own cancellation registration.
    async fn monitor(&self) {
        loop {
            tokio::time::sleep(Duration::from_millis(200)).await;
            if self
                .blocking(|job| {
                    job.live()?;
                    let choice = job.ticket.choice()?;
                    choice
                        .plugin
                        .attached(&job.registry()?)
                        .map_err(|_| denied())?;
                    choice.file.check(job.profile()?)?;
                    if job.ticket.authorized_at.get().is_some() {
                        job.policy()?;
                    }
                    Ok(())
                })
                .await
                .is_err()
            {
                return;
            }
        }
    }
    async fn call(&self, channel: Option<Endpoint>, deadline: Instant) -> Result<()> {
        self.live()?;
        let request_id = Uuid::new_v4().to_string();
        let registry = self.ticket.registry.upgrade().ok_or_else(denied)?;
        let _request = InFlight(registry.clone(), request_id.clone());
        self.blocking(move |job| {
            let t = &job.ticket;
            let selected = t.choice()?;
            selected.file.check(job.profile()?)?;
            job.policy()?;
            // No speech can be sent by prepare/start. A new, short read
            // permit guards the PCM transfer once both calls have returned.
            job.permit(deadline.min(Instant::now() + Duration::from_secs(3)))?
                .check_current()
                .map_err(|_| denied())?;
            selected
                .plugin
                .invoke(
                    &registry,
                    &request_id,
                    &t.selection,
                    channel,
                    deadline,
                    &t.cancel,
                    || job.live().is_ok(),
                )
                .map_err(|_| denied())
        })
        .await
    }

    async fn decode(&self, deadline: Instant) -> Result<Value> {
        let t = &self.ticket;
        // Pin through completion. The signed host independently verifies
        // the same catalog digest before first loading its CPU context.
        let _model = self
            .blocking(|job| {
                job.live()?;
                let selected = job.ticket.choice()?;
                selected
                    .plugin
                    .reverify(&job.registry()?)
                    .map_err(|_| denied())?;
                let pin =
                    selected
                        .file
                        .pin_model(job.profile()?, &job.ticket.selection, &|| job.ticket.live())?;
                selected.file.check(job.profile()?)?;
                selected.file.verify_audio(job.profile()?)?;
                job.authorize()?;
                Ok(pin)
            })
            .await?;
        self.call(None, deadline).await?;
        let (_route, channel, mut peer) = Route::pair().await.map_err(|_| denied())?;
        self.call(Some(channel), deadline).await?;
        let (pcm, permit) = self
            .blocking(move |job| {
                job.live()?;
                let selected = job.ticket.choice()?;
                selected
                    .plugin
                    .reverify(&job.registry()?)
                    .map_err(|_| denied())?;
                selected.file.check(job.profile()?)?;
                let pcm = selected.file.read(job.profile()?)?;
                job.policy()?;
                let permit = job.permit(deadline.min(Instant::now() + Duration::from_secs(5)))?;
                job.live()?;
                Ok((pcm, permit))
            })
            .await?;
        for chunk in pcm.chunks(4096) {
            self.live()?;
            permit.check_current().map_err(|_| denied())?;
            write_audio(&mut peer, chunk).await.map_err(|_| denied())?;
        }
        self.live()?;
        permit.check_current().map_err(|_| denied())?;
        finish_audio(&mut peer).await.map_err(|_| denied())?;
        drop((pcm, permit));
        let first = read_reply(&mut peer).await.map_err(|_| denied())?;
        if !matches!(first, Reply::Transcript(_)) {
            return Err(denied());
        }
        let last = read_reply(&mut peer).await.map_err(|_| denied())?;
        let text = receive(first, last, &t.selection.model_id, t.epoch)?;
        // An approval or completed RPC alone cannot make text visible.
        // Check the exact reviewed inputs once more after inference.
        self.blocking(move |job| {
            job.live()?;
            let t = &job.ticket;
            let selected = t.choice()?;
            selected
                .plugin
                .reverify(&job.registry()?)
                .map_err(|_| denied())?;
            selected
                .file
                .pin_model(job.profile()?, &t.selection, &|| t.live())?;
            selected.file.verify_audio(job.profile()?)?;
            job.policy()?;
            job.publish(|| {
                t.transition(RUNNING, READY)?;
                *t.text.lock().map_err(|_| denied())? = Some(text);
                Ok(json!({
                    "context": t.context, "review": t.id,
                    "expiresAtMs": t.expires(), "ready": true
                }))
            })
        })
        .await
    }

    pub(super) async fn transcribe(&self) -> Result<Value> {
        let mut attempt = Attempt(Some(self));
        let deadline = self.ticket.until.min(Instant::now() + DECODE_LIMIT);
        let result = tokio::select! {
            biased;
            _=self.ticket.cancel.cancelled()=>Err(denied()),
            _=tokio::time::sleep_until(tokio::time::Instant::from_std(deadline))=>Err(denied()),
            _=self.monitor()=>Err(denied()),
            received=self.decode(deadline)=>received,
        };
        if result.is_ok() {
            attempt.0 = None;
        }
        result
    }
}
