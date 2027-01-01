//! A cross-window open uses two different proofs. The requester already knows
//! the consumed grant. A fresh notice travels only to the owning WebView.
//! Neither proof grants access to another window's document capability.
use super::{Lease, Lifecycle, Offline, Owner, Preview, Result, new_token, stale};
use crate::viewer::local_html::{pending::GrantRecord, too_large};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::oneshot;

const MAX_ACTIVATIONS: usize = 256;
const FOCUS_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Version {
    pub id: String,
    pub generation: u64,
}

struct Delivery {
    notice: String,
    accepting: bool,
    acknowledged: oneshot::Sender<Version>,
}

struct Intent {
    from: Lease,
    to: Lease,
    document: Version,
    request_id: String,
    expires: Instant,
    delivery: Option<Delivery>,
}

#[derive(Default)]
pub(super) struct Activations(HashMap<String, Intent>);

impl Activations {
    pub(super) fn forget_document(&mut self, id: &str) {
        self.0.retain(|_, intent| intent.document.id != id);
    }

    pub(super) fn forget_window(&mut self, lease: &Lease) {
        self.0
            .retain(|_, intent| intent.from != *lease && intent.to != *lease);
    }

    fn prune(&mut self, now: Instant) {
        self.0.retain(|_, intent| {
            now < intent.expires
                && intent
                    .delivery
                    .as_ref()
                    .is_none_or(|d| !d.acknowledged.is_closed())
        });
    }
}

impl Lifecycle {
    pub(super) fn offer_focus(
        &mut self,
        from: &Lease,
        doc: &Offline,
        record: GrantRecord,
    ) -> Result<()> {
        let instance = self
            .windows
            .get(&doc.owner_window)
            .ok_or_else(|| stale("other-window"))?;
        let request_id = record.request_id.ok_or_else(|| stale("grant-request"))?;
        self.activations.prune(Instant::now());
        if self.activations.0.len() >= MAX_ACTIVATIONS {
            return Err(too_large("too-many-activations"));
        }
        self.activations.0.insert(
            record.grant_id,
            Intent {
                from: from.clone(),
                to: Lease {
                    label: doc.owner_window.clone(),
                    instance: instance.clone(),
                },
                document: Version {
                    id: doc.document_id.clone(),
                    generation: doc.document_generation,
                },
                request_id,
                expires: record.expires_at_instant,
                delivery: None,
            },
        );
        Ok(())
    }
}

/// Dropping the command, a timed-out response or a failed event delivery
/// withdraws that exact notice. A retry needs a fresh explicit open.
pub(crate) struct PendingFocus<'a> {
    owner: &'a Owner,
    grant_id: String,
    pub target: String,
    pub notice: String,
    expires: Instant,
    response: oneshot::Receiver<Version>,
}

impl PendingFocus<'_> {
    pub(crate) async fn wait(mut self) -> Result<Version> {
        tokio::time::timeout_at(self.expires.into(), &mut self.response)
            .await
            .map_err(|_| stale("focus-timeout"))?
            .map_err(|_| stale("other-window"))
    }
}

impl Drop for PendingFocus<'_> {
    fn drop(&mut self) {
        let mut state = self.owner.lifecycle();
        let intents = &mut state.activations.0;
        if intents
            .get(&self.grant_id)
            .and_then(|intent| intent.delivery.as_ref())
            .is_some_and(|delivery| delivery.notice == self.notice)
        {
            intents.remove(&self.grant_id);
        }
    }
}

impl Owner {
    pub(crate) fn begin_focus(
        &self,
        from: &Lease,
        grant_id: &str,
        request_id: &str,
    ) -> Result<PendingFocus<'_>> {
        let mut state = self.lifecycle();
        state.verify(from)?;
        let now = Instant::now();
        state.activations.prune(now);
        let intent = state
            .activations
            .0
            .get(grant_id)
            .filter(|i| i.from == *from && i.request_id == request_id && i.delivery.is_none())
            .ok_or_else(|| stale("focus-request"))?;
        state.verify(&intent.to)?;
        self.current(&intent.to, &intent.document.id, intent.document.generation)?;
        let target = intent.to.label.clone();
        let expires = intent.expires.min(now + FOCUS_TIMEOUT);
        let notice = new_token();
        let (acknowledged, response) = oneshot::channel();
        let intent = state
            .activations
            .0
            .get_mut(grant_id)
            .expect("validated intent");
        intent.delivery = Some(Delivery {
            notice: notice.clone(),
            accepting: false,
            acknowledged,
        });
        intent.expires = expires;
        Ok(PendingFocus {
            owner: self,
            grant_id: grant_id.to_owned(),
            target,
            notice,
            expires,
            response,
        })
    }

    pub(crate) fn cancel_focus(
        &self,
        from: &Lease,
        grant_id: &str,
        request_id: &str,
    ) -> Result<()> {
        let mut state = self.lifecycle();
        state.verify(from)?;
        let intents = &mut state.activations.0;
        if intents
            .get(grant_id)
            .is_some_and(|i| i.from == *from && i.request_id == request_id)
        {
            intents.remove(grant_id);
        }
        Ok(())
    }

    /// Never hold a document lock through platform window operations. Verify
    /// both leases and the exact generation on both sides of the focus call.
    pub(crate) fn accept_focus(
        &self,
        to: &Lease,
        notice: &str,
        focus_window: impl FnOnce() -> bool,
    ) -> Result<Preview> {
        let claim = |state: &mut Lifecycle, accepting: bool| -> Result<(String, Arc<Offline>)> {
            state.verify(to)?;
            state.activations.prune(Instant::now());
            let (id, intent) = state
                .activations
                .0
                .iter()
                .find(|(_, item)| {
                    item.to == *to
                        && item
                            .delivery
                            .as_ref()
                            .is_some_and(|d| d.notice == notice && d.accepting == accepting)
                })
                .ok_or_else(|| stale("focus-notice"))?;
            state.verify(&intent.from)?;
            let doc = self.current(to, &intent.document.id, intent.document.generation)?;
            Ok((id.clone(), doc))
        };
        {
            let mut state = self.lifecycle();
            let (id, _) = claim(&mut state, false)?;
            state
                .activations
                .0
                .get_mut(&id)
                .and_then(|intent| intent.delivery.as_mut())
                .expect("claimed delivery")
                .accepting = true;
        }
        let focused = focus_window();
        let mut state = self.lifecycle();
        let (id, doc) = claim(&mut state, true)?;
        let intent = state.activations.0.remove(&id).expect("claimed intent");
        if !focused {
            return Err(stale("other-window"));
        }
        let mut profile = self.scope.active()?;
        let preview = Self::activate_checked(&mut state, &mut profile, &doc);
        let receipt = Version {
            id: preview.id.clone(),
            generation: preview.generation,
        };
        if intent
            .delivery
            .expect("claimed delivery")
            .acknowledged
            .send(receipt)
            .is_err()
        {
            // No response escaped the lifecycle lock. Restore the unopened
            // reference if the original command went away during delivery.
            if doc.needs_open {
                profile.install(&preview.id, doc);
            }
            return Err(stale("focus-cancelled"));
        }
        Ok(preview)
    }
}
