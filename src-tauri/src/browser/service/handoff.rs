//! A source WebView must settle the real receipt before we can destroy it.
//! Address input is never included in snapshots, request caches or events.
use super::{BrowserService, EmitJob, Inner};
use crate::browser::session::TransferState;
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub(super) struct Handoff {
    id: String,
    source: String,
    lease: String,
    epoch: u64,
    target: String,
    group: String,
    target_lease: String,
    moved: Vec<String>,
    closing: bool,
    expires: Instant,
    drafts: Option<HashMap<String, String>>,
}

impl BrowserService {
    pub(crate) fn expire_handoffs(&self) {
        self.lock()
            .handoffs
            .retain(|entry| entry.expires > Instant::now());
    }

    pub(crate) fn awaits_handoff(inner: &Inner, window: &str) -> bool {
        inner.handoffs.iter().any(|h| {
            h.source == window && h.closing && h.drafts.is_none() && h.expires > Instant::now()
        })
    }
    pub(crate) fn track_handoff(
        &self,
        inner: &mut Inner,
        transfer: &TransferState,
        moved: &[String],
        closing: bool,
    ) {
        let Some(lease) = inner.session.active_lease_for(&transfer.target_window) else {
            return;
        };
        inner
            .handoffs
            .retain(|entry| entry.expires > Instant::now());
        inner.handoffs.push(Handoff {
            id: transfer.id.clone(),
            source: transfer.source_window.clone(),
            lease: transfer.source_lease_id.clone(),
            epoch: transfer.source_epoch,
            target: transfer.target_window.clone(),
            group: transfer.target_group_id.clone(),
            target_lease: lease.lease_id.clone(),
            moved: moved.to_vec(),
            closing,
            expires: Instant::now() + Duration::from_secs(30),
            drafts: None,
        });
    }

    pub(crate) fn acknowledge_transfer(
        &self,
        label: &str,
        id: &str,
        lease: &str,
        epoch: u64,
        drafts: HashMap<String, String>,
    ) -> bool {
        let mut inner = self.lock();
        let Some(index) = inner.handoffs.iter().position(|h| {
            h.id == id
                && h.source == label
                && h.lease == lease
                && h.epoch == epoch
                && h.expires > Instant::now()
                && h.drafts.is_none()
        }) else {
            return false;
        };
        let h = &inner.handoffs[index];
        if drafts
            .iter()
            .any(|(tab, text)| !h.moved.contains(tab) || text.len() > 16384)
            || inner
                .session
                .active_lease_for(label)
                .is_some_and(|l| l.lease_id != lease || l.epoch != epoch)
        {
            return false;
        }
        let closing = h.closing && inner.session.group_for_window(label).is_none();
        if !drafts.is_empty() {
            let target = h.target.clone();
            inner.handoffs[index].drafts = Some(drafts);
            self.push_change(
                &mut inner,
                &target,
                "address",
                None,
                None,
                serde_json::json!({"transferId":id}),
            );
        } else {
            inner.handoffs.remove(index);
        }
        if closing {
            inner.closing_windows.insert(label.to_owned());
            inner.outbox.push(EmitJob::CloseWindow {
                window: label.to_owned(),
            });
        }
        drop(inner);
        self.flush();
        true
    }

    /// A notification can arrive before the target renderer finishes mounting.
    /// Return only IDs. The one-shot take still validates the live lease and tab.
    pub(crate) fn pending_handoffs(&self, label: &str, group: &str, lease: &str) -> Vec<String> {
        let now = Instant::now();
        self.lock()
            .handoffs
            .iter()
            .filter(|h| {
                h.target == label
                    && h.group == group
                    && h.target_lease == lease
                    && h.expires > now
                    && h.drafts.is_some()
            })
            .map(|h| h.id.clone())
            .collect()
    }

    pub(crate) fn take_transfer_drafts(
        &self,
        label: &str,
        lease: &str,
        epoch: u64,
        id: &str,
    ) -> Option<HashMap<String, String>> {
        let mut inner = self.lock();
        let active = inner.session.active_lease_for(label)?;
        if active.lease_id != lease || active.epoch != epoch {
            return None;
        }
        let index = inner.handoffs.iter().position(|h| {
            h.id == id
                && h.target == label
                && h.group == active.group_id
                && h.target_lease == lease
                && h.expires > Instant::now()
                && h.drafts.is_some()
        })?;
        let h = inner.handoffs.remove(index);
        let group = inner.session.group(&h.group)?;
        let mut drafts = h.drafts?;
        drafts.retain(|tab, _| group.tabs.iter().any(|t| t.id == *tab));
        Some(drafts)
    }
}
