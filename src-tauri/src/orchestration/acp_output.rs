//! Private ACP v2 text in one physical, offline session. A whole update
//! replaces a message in place. Chunks append to that message only. A
//! thought, tool or foreign session is never part of the review.
use super::super::output_review::follow::{History, Sending, Staged};
use crate::orchestration::{
    executor::EphemeralSecretFilter, search_projection::restricted, store::now_ms,
};
use serde_json::Value;
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

const MAX_BYTES: usize = 32 * 1024;
const MAX_BLOCKS: usize = 128;
const TTL: Duration = Duration::from_secs(300);

#[derive(Default)]
struct Body {
    messages: Vec<(String, Zeroizing<String>)>,
    updates: usize,
    blocks: usize,
    incoming: usize,
}

fn block(value: &Value) -> Option<&str> {
    let part = value.as_object()?;
    if part.get("type")?.as_str()? != "text"
        || part
            .keys()
            .any(|k| !matches!(k.as_str(), "type" | "text" | "_meta"))
    {
        return None;
    }
    part.get("text")?.as_str()
}

impl Body {
    fn apply(&mut self, item: &Value, whole: bool) -> Option<()> {
        self.updates += 1;
        if self.updates > MAX_BLOCKS
            || item.as_object()?.keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "sessionUpdate" | "messageId" | "content" | "_meta"
                )
            })
        {
            return None;
        }
        let id = item.get("messageId")?.as_str()?;
        if id.trim().is_empty() || id.len() > 128 || id.chars().any(char::is_control) {
            return None;
        }
        let index = if let Some(position) = self.messages.iter().position(|(known, _)| known == id)
        {
            position
        } else {
            if self.messages.len() >= 8 {
                return None;
            }
            self.messages
                .push((id.to_owned(), Zeroizing::new(String::new())));
            self.messages.len() - 1
        };
        let Some(content) = item.get("content") else {
            return whole.then_some(());
        };
        let parts: &[Value] = if whole {
            if content.is_null() {
                &[]
            } else {
                content.as_array()?
            }
        } else {
            std::slice::from_ref(content)
        };
        self.blocks = self.blocks.checked_add(parts.len())?;
        if self.blocks > MAX_BLOCKS {
            return None;
        }
        let prior = self
            .messages
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != index)
            .map(|(_, (_, text))| text.len())
            .sum::<usize>();
        let target = &mut self.messages[index].1;
        if whole {
            *target = Zeroizing::new(String::new());
        }
        for part in parts {
            let value = block(part)?;
            self.incoming = self.incoming.checked_add(value.len())?;
            if self.incoming > MAX_BYTES * 4 || value.len() > MAX_BYTES - prior - target.len() {
                return None;
            }
            target.push_str(value);
        }
        Some(())
    }

    fn check(&self) -> bool {
        let filter = EphemeralSecretFilter::new(0, vec![]);
        let mut joined = Zeroizing::new(String::new());
        for (_, text) in &self.messages {
            if text.is_empty() {
                continue;
            }
            if text.trim().is_empty() || restricted(text,&filter)
                || text.contains("AIza") || text.chars().any(|c|
                    matches!(c,'\u{061c}'|'\u{200b}'..='\u{200f}'|'\u{2060}'..='\u{206f}'|'\u{feff}')){
                return false;
            }
            joined.push_str(text);
        }
        !joined.is_empty() && !joined.contains("AIza") && !restricted(&joined, &filter)
    }
}

struct Pending {
    body: Arc<Mutex<Option<Body>>>,
    nonce: String,
    start: Instant,
    expires: i64,
}

impl Pending {
    fn new() -> Option<Self> {
        let body = Arc::new(Mutex::new(Some(Body::default())));
        let weak = Arc::downgrade(&body);
        let expires = now_ms().checked_add(TTL.as_millis() as i64)?;
        let start = Instant::now();
        tokio::runtime::Handle::try_current()
            .ok()?
            .spawn(async move {
                tokio::time::sleep_until(tokio::time::Instant::from_std(start + TTL)).await;
                if let Some(still_live) = weak.upgrade() {
                    still_live.lock().unwrap_or_else(|e| e.into_inner()).take();
                }
            });
        Some(Self {
            body,
            nonce: uuid::Uuid::new_v4().to_string(),
            start,
            expires,
        })
    }

    fn live(&self) -> bool {
        now_ms() < self.expires && self.start.elapsed() < TTL
    }
}

#[derive(Default)]
pub(super) struct Capture {
    prior: Option<Arc<History>>,
    follow: Option<Staged>,
    prompt: Option<u64>,
    accepted: Option<String>,
    pending: Option<Pending>,
    invalid: bool,
}

pub(in crate::orchestration::acp_actor) struct Complete<'a> {
    pub prior: Option<&'a History>,
    pub ids: Vec<&'a str>,
    pub prompt: u64,
    pub message: &'a str,
    pub nonce: &'a str,
    pub expires: i64,
    pub parts: Vec<&'a str>,
}

impl Capture {
    pub(super) fn begin(&mut self, id: u64) {
        if self.prompt.replace(id).is_some() {
            // Never offer a previous answer to a follow-up prompt.
            self.hide();
        }
    }

    pub(super) fn hide(&mut self) {
        self.invalid = true;
        self.follow = None;
        self.pending = None;
        self.accepted = None;
    }

    pub(super) fn observe(&mut self, update: &Value, eligible: bool) {
        if self.invalid {
            return;
        }
        let whole = match update["sessionUpdate"].as_str() {
            Some("agent_message") => true,
            Some("agent_message_chunk") => false,
            _ => return,
        };
        if !eligible || self.prompt.is_none() || self.accepted.is_some() {
            self.hide();
            return;
        }
        if self.pending.is_none() {
            self.pending = Pending::new();
        }
        let success = self
            .pending
            .as_ref()
            .filter(|p| p.live())
            .and_then(|p| p.body.lock().ok()?.as_mut()?.apply(update, whole));
        if success.is_none() {
            self.hide();
        }
    }

    pub(super) fn complete(&mut self, message: &str, reason: &str) {
        if reason != "end_turn" || self.invalid || self.accepted.is_some() || self.pending.is_none()
        {
            self.hide();
        } else {
            self.accepted = Some(message.to_owned());
        }
    }

    pub(super) fn reviewed<T>(&self, read: impl FnOnce(Complete<'_>) -> T) -> Option<T> {
        let item = self.pending.as_ref().filter(|v| v.live())?;
        let guard = item.body.lock().ok()?;
        let body = guard.as_ref().filter(|v| v.check())?;
        let parts = body
            .messages
            .iter()
            .map(|(_, text)| text.as_str())
            .filter(|s| !s.is_empty())
            .collect();
        Some(read(Complete {
            prior: self.prior.as_deref(),
            ids: body.messages.iter().map(|(id, _)| id.as_str()).collect(),
            prompt: self.prompt?,
            message: self.accepted.as_deref()?,
            nonce: &item.nonce,
            expires: item.expires,
            parts,
        }))
    }
}

impl super::State {
    pub(in crate::orchestration::acp_actor) fn capture_text(&mut self) {
        self.output = Some(Capture::default());
    }

    pub(in crate::orchestration::acp_actor) fn read_text<T>(
        &self,
        read: impl FnOnce(Complete<'_>) -> T,
    ) -> Option<T> {
        if !self.awaiting_text_review() {
            return None;
        }
        let output = self.output.as_ref()?;
        if output.follow.is_some() {
            return None;
        }
        output.reviewed(read)
    }

    fn awaiting_text_review(&self) -> bool {
        !self.failed
            && !self.closed
            && self.closing.is_none()
            && self.opening.is_none()
            && self.turn.is_none()
            && self.foreground == super::Foreground::Idle
            && self.background.quiet()
    }

    // Installing a wake requires a live answer. The old answer is no longer
    // readable once queued. Any late amendment invalidates the wake too.
    pub(in crate::orchestration::acp_actor) fn queue_text(&mut self, pending: Staged) {
        if let Some(output) = self.output.as_mut() {
            output.follow = Some(pending);
        }
    }

    pub(in crate::orchestration::acp_actor) fn take_follow_up(&mut self) -> Option<Sending> {
        if !self.awaiting_text_review() {
            return None;
        }
        let output = self.output.as_mut()?;
        let staged = output.follow.take()?;
        let sending = output.reviewed(|answer| staged.take(answer.nonce))?.ok()?;
        *output = Capture {
            prior: Some(sending.history.clone()),
            ..Default::default()
        };
        Some(sending)
    }

    pub(in crate::orchestration::acp_actor) fn clear_text(&mut self) {
        if let Some(output) = &mut self.output {
            output.hide();
        }
    }
}

#[cfg(test)]
#[path = "acp_output_tests.rs"]
mod tests;
