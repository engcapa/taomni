//! A source WebView must settle the real receipt before we can destroy it.
//! Address input is never included in snapshots, request caches or events.
use super::{BrowserService, EmitJob, Inner};
use crate::browser::session::TransferState;
use std::collections::HashMap;
use std::sync::Arc;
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
    /// Read an existing commit, never approve, acknowledge, or repeat a move.
    /// The source group/lease was removed on commit: a newly bound source
    /// window or a changed destination cannot take over this recovery path.
    pub(crate) fn pending_source_close_receipt(
        self: &Arc<Self>,
        source: &str,
        id: &str,
        lease: &str,
        epoch: u64,
        group: &str,
    ) -> Option<serde_json::Value> {
        if !self.owns_event_window(source)
            || [id, lease, group]
                .iter()
                .any(|v| v.is_empty() || v.len() > 128)
        {
            return None;
        }
        let inner = self.lock();
        if inner.down
            || inner.exiting
            || inner.session.group_for_window(source).is_some()
            || inner.session.active_lease_for(source).is_some()
        {
            return None;
        }
        let h = inner.handoffs.iter().find(|h| {
            h.id == id
                && h.source == source
                && h.lease == lease
                && h.epoch == epoch
                && h.closing
                && h.drafts.is_none()
                && h.expires > Instant::now()
        })?;
        let target = inner.session.active_lease_for(&h.target)?;
        let dst = inner.session.group(&h.group)?;
        if target.lease_id != h.target_lease
            || target.group_id != h.group
            || dst.window_label != h.target
            || h.moved.is_empty()
            || !h
                .moved
                .iter()
                .all(|id| dst.tabs.iter().any(|t| t.id == *id))
        {
            return None;
        }
        let terminal = super::super::close_guard::transfer_terminal(self, id)?;
        if terminal.status != "committed"
            || terminal.source_window != source
            || terminal.source_lease_id != lease
            || terminal.source_epoch != epoch
            || terminal.source_group_id != group
            || terminal.moved_tab_ids != h.moved
            || !terminal.stay_tab_ids.is_empty()
        {
            return None;
        }
        let destination = h.target.clone();
        drop(inner);
        if !self.owns_event_window(source) || !self.owns_event_window(&destination) {
            return None;
        }
        Some(super::super::session_transfer::terminal_response(
            &terminal, true,
        ))
    }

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

    /// A transfer notification can disappear with an old event listener.
    /// Only the current, original destination may rediscover an outstanding
    /// ID for its active web tab. This lookup releases no text and does not
    /// consume, renew or rebind the original one-shot receipt.
    pub(crate) fn pending_address_transfer(
        &self,
        label: &str,
        lease: &str,
        epoch: u64,
        group: &str,
        tab: &str,
    ) -> Option<String> {
        let inner = self.lock();
        let active = inner.session.active_lease_for(label)?;
        if active.lease_id != lease || active.epoch != epoch || active.group_id != group {
            return None;
        }
        let destination = inner.session.group(group)?;
        if destination.active_tab_id.as_deref() != Some(tab)
            || !destination
                .tabs
                .iter()
                .any(|t| t.id == tab && t.kind == crate::browser::model::TabKind::Web)
        {
            return None;
        }
        let handoff = inner.handoffs.iter().rev().find(|h| {
            h.target == label
                && h.group == group
                && h.target_lease == lease
                && h.moved.iter().any(|id| id == tab)
        })?;
        (handoff.expires > Instant::now() && handoff.drafts.as_ref()?.contains_key(tab))
            .then(|| handoff.id.clone())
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
