//! One deposit lease for one selected statement source. The challenge is
//! public. Only an issuer signature for that challenge can fill this slot.
use super::*;
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

#[path = "pickup.rs"]
mod pickup;
use pickup::Handoff;
pub(in crate::orchestration) use pickup::PICKUP;

#[path = "signed_page.rs"]
mod signed_page;
pub(in crate::orchestration) use signed_page::{AUDIENCE, deposit};

const WINDOW_MS: i64 = 300_000;

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Operation {
    Options {},
    Open {
        confirmed: bool,
    },
    OpenIssuer {
        confirmed: bool,
        #[serde(rename = "allowPickup")]
        allow_pickup: bool,
    },
    Status {
        challenge: String,
    },
    Stop {
        challenge: String,
    },
    Review {
        challenge: String,
    },
    Apply {
        challenge: String,
        review: String,
        confirmed: bool,
    },
}

struct Input {
    proof: Zeroizing<String>,
    page: Zeroizing<String>,
}

struct Window {
    source: Source,
    epoch: u64,
    pins: [u8; 32],
    challenge: String,
    issued: i64,
    opened: Instant,
    stop: CancellationToken,
    input: Option<Input>,
    handoff: Handoff,
}

impl Drop for Window {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

impl Window {
    fn check_clock(&self, epoch: u64, now: i64) -> Result<()> {
        if self.epoch != epoch
            || !(self.issued..self.issued + WINDOW_MS).contains(&now)
            || self.opened.elapsed() >= Duration::from_millis(WINDOW_MS as u64)
            || self.pins != trust::authority_version()
        {
            return Err(stale());
        }
        Ok(())
    }

    fn verify(&self, store: &OrchestrationStore, epoch: u64, challenge: &str) -> Result<()> {
        let now = now_ms();
        self.check_clock(epoch, now)?;
        self.handoff.check(store, &self.source)?;
        if self.challenge != challenge
            || store.generation() != self.source.generation
            || source::selected(store, &self.source.reference, &self.source.head, now)?
                != self.source
        {
            return Err(stale());
        }
        Ok(())
    }

    fn status(&self) -> Value {
        let status = if self.input.is_some() {
            "received"
        } else {
            "listening"
        };
        let mut result = json!({"status":status,"challenge":self.challenge,"generation":self.source.generation,
            "before":self.source.view(),"issuedAtMs":self.issued,"expiresAtMs":self.issued + WINDOW_MS});
        self.handoff.project(&mut result);
        result
    }
}

#[derive(Default)]
pub(in crate::orchestration) struct Receiver(
    Arc<Mutex<Option<Window>>>,
    #[cfg(test)] pub(in crate::orchestration) std::sync::OnceLock<String>,
);

impl Receiver {
    #[cfg(test)]
    pub(in crate::orchestration) fn elapse(&self) {
        self.0.lock().unwrap().as_mut().unwrap().opened -= Duration::from_millis(WINDOW_MS as u64);
    }

    pub(in crate::orchestration) fn revoke(&self) {
        if let Ok(mut slot) = self.0.lock() {
            slot.take();
        }
    }

    fn open(&self, source: Source, epoch: u64, handoff: Handoff) -> Result<Value> {
        if source.sequence >= page::LIMIT {
            return Err(invalid());
        }
        let mut slot = self.0.lock().map_err(|_| stale())?;
        let now = now_ms();
        if slot
            .as_ref()
            .is_some_and(|w| w.check_clock(epoch, now).is_ok())
        {
            return Err(stale());
        }
        let challenge = Uuid::new_v4().to_string();
        let stop = CancellationToken::new();
        let window = Window {
            source,
            epoch,
            pins: trust::authority_version(),
            challenge: challenge.clone(),
            issued: now,
            opened: Instant::now(),
            stop: stop.clone(),
            input: None,
            handoff,
        };
        let value = window.status();
        let deadline = window.opened + Duration::from_millis(WINDOW_MS as u64);
        *slot = Some(window);
        let weak = Arc::downgrade(&self.0);
        // A closing WebView might never send a cancellation. Drop the page
        // even when no further IPC reaches this process.
        tauri::async_runtime::spawn(async move {
            tokio::select! {
                _ = stop.cancelled() => {}
                _ = tokio::time::sleep_until(deadline.into()) => {
                    if let Some(slot) = weak.upgrade()
                        && let Ok(mut slot) = slot.lock()
                        && slot.as_ref().is_some_and(|v| v.challenge == challenge)
                    {
                        slot.take();
                    }
                }
            }
        });
        Ok(value)
    }
}

fn decide(
    owner: &OrchestrationService,
    epoch: u64,
    store: &mut OrchestrationStore,
    window: &Window,
    action: Action,
) -> Result<Value> {
    let permit = Permit::begin(owner, epoch, &action)?;
    let input = window.input.as_ref().ok_or_else(stale)?;
    let page = input.verify(window, now_ms())?;
    let mut result = permit.finish(
        owner,
        epoch,
        store,
        &window.source,
        &page,
        Some(&window.challenge),
    )?;
    window.check_clock(epoch, now_ms())?;
    result["challenge"] = json!(window.challenge);
    window.handoff.project(&mut result);
    if let Some(end) = result["expiresAtMs"].as_i64() {
        result["expiresAtMs"] = json!(end.min(window.issued + WINDOW_MS));
    }
    Ok(result)
}

pub(super) fn execute(
    owner: &OrchestrationService,
    epoch: u64,
    generation: &str,
    reference: &str,
    after: &str,
    operation: &Operation,
) -> Result<Value> {
    if !owner.is_primary_writer() || owner.is_read_only() || generation != owner.generation() {
        return Err(invalid());
    }
    let receiver = &owner.billing_receiver;
    let challenge = match operation {
        Operation::Open { .. } | Operation::OpenIssuer { .. } | Operation::Options {} => {
            let store = owner.store_guard()?;
            let _guard = owner.authority_guard(COMMAND, epoch)?;
            if generation != store.generation() {
                return Err(stale());
            }
            let source = source::selected(&store, reference, after, now_ms())?;
            let handoff = match operation {
                Operation::Options {} => {
                    let enabled = pickup::eligible(&store, &source)?;
                    return Ok(json!({"generation":generation,"status":"options",
                        "before":source.view(),"pickup":enabled}));
                }
                Operation::Open { confirmed: true } => Handoff::Manual,
                Operation::OpenIssuer {
                    confirmed: true,
                    allow_pickup: true,
                } if pickup::eligible(&store, &source)? => Handoff::Waiting,
                _ => return Err(invalid()),
            };
            return receiver.open(source, epoch, handoff);
        }
        Operation::Status { challenge }
        | Operation::Stop { challenge }
        | Operation::Review { challenge }
        | Operation::Apply { challenge, .. } => challenge,
    };

    let matches = |w: &Window| {
        w.challenge == *challenge
            && w.source.reference == reference
            && w.source.head == after
            && w.epoch == epoch
            && w.source.generation == generation
    };
    if matches!(operation, Operation::Status { .. } | Operation::Stop { .. }) {
        let store = owner.store_guard()?;
        let _guard = owner.authority_guard(COMMAND, epoch)?;
        let mut slot = receiver.0.lock().map_err(|_| stale())?;
        let window = slot.as_ref().filter(|w| matches(w)).ok_or_else(stale)?;
        if matches!(operation, Operation::Stop { .. }) {
            slot.take();
            return Ok(json!({"status":"stopped","generation":generation,"challenge":challenge}));
        }
        if window.verify(&store, epoch, challenge).is_err() {
            slot.take();
            return Err(stale());
        }
        return Ok(window.status());
    }

    // Acquire the writer first, as for the private-file path. Stop, Vault
    // revocation and a replacement cannot supply another page to this caller.
    let value = owner.commit_admitted(COMMAND, epoch, |store| {
        let mut slot = receiver.0.lock().map_err(|_| stale())?;
        let window = slot.as_ref().filter(|w| matches(w)).ok_or_else(stale)?;
        if window.verify(store, epoch, challenge).is_err() {
            slot.take();
            return Err(stale());
        }
        let source_ref = reference.to_owned();
        let after = after.to_owned();
        match operation {
            Operation::Review { .. } => {
                let result = decide(
                    owner,
                    epoch,
                    store,
                    window,
                    Action::Review { source_ref, after },
                );
                if result.is_err() {
                    slot.take();
                }
                result
            }
            Operation::Apply {
                review, confirmed, ..
            } => {
                // Once submission starts, even a rollback needs a new deposit.
                let window = slot.take().ok_or_else(stale)?;
                decide(
                    owner,
                    epoch,
                    store,
                    &window,
                    Action::Apply {
                        source_ref,
                        after,
                        review: review.clone(),
                        confirmed: *confirmed,
                    },
                )
            }
            _ => Err(invalid()),
        }
    })?;
    let _guard = owner.authority_guard(COMMAND, epoch)?;
    Ok(value)
}
