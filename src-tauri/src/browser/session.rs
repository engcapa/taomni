//! Authoritative logical session state for the built-in browser (design §4/§5).
//!
//! One profile owns exactly one logical session. Every tab belongs to exactly
//! one group owned by one window: the main window (`main`) or a detached
//! window (`browser-<uuid>`). Leases, epochs, revisions and pending window
//! transfers are tracked here; no native handles live in this module so the
//! logic is unit-testable without WebKit.
//!
//! Revisions: `revision` increments for every snapshot-visible change and
//! drives `browser_apply`'s optimistic concurrency. Layout updates, download
//! progress, find results and notices carry the current revision without
//! bumping it (contract §1, lead revision addendum).

use super::checkpoint::{CheckpointGroup, CheckpointTab, WorkingCheckpoint};
use super::model::{
    BrowserError, BrowserRect, DEFAULT_ZOOM, ErrorCode, GroupSnapshot, LayoutAction, MAX_ZOOM,
    MIN_ZOOM, OpenResource,
};
use super::session_load::LoadScheduler;

mod tab;
pub(crate) use tab::*;

pub(crate) const MAIN_WINDOW: &str = "main";
pub(crate) const DETACHED_PREFIX: &str = "browser-";

pub(crate) fn new_id(prefix: &str) -> String {
    format!("{prefix}-{}", uuid::Uuid::new_v4().simple())
}

pub(crate) fn is_detached_label(label: &str) -> bool {
    label
        .strip_prefix(DETACHED_PREFIX)
        .is_some_and(|rest| !rest.is_empty() && rest.len() <= 64)
}

pub(crate) fn detached_uuid(label: &str) -> Option<&str> {
    label.strip_prefix(DETACHED_PREFIX)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GroupKind {
    Main,
    Detached,
}

#[derive(Debug, Clone)]
pub(crate) struct LayoutState {
    pub rect: BrowserRect,
    pub visible: bool,
    pub seq: u64,
}

#[derive(Debug, Clone)]
pub(crate) struct GroupState {
    pub id: String,
    pub window_label: String,
    pub kind: GroupKind,
    pub active_tab_id: Option<String>,
    pub tabs: Vec<TabState>,
    pub created_seq: u64,
    pub layout: Option<LayoutState>,
}

impl GroupState {
    pub fn to_snapshot(&self) -> GroupSnapshot {
        GroupSnapshot {
            id: self.id.clone(),
            window_label: self.window_label.clone(),
            active_tab_id: self.active_tab_id.clone(),
            tabs: self
                .tabs
                .iter()
                .enumerate()
                .map(|(order, tab)| tab.to_snapshot(order))
                .collect(),
        }
    }

    pub fn active_tab(&self) -> Option<&TabState> {
        let id = self.active_tab_id.as_ref()?;
        self.tabs.iter().find(|tab| &tab.id == id)
    }

    pub fn active_index(&self) -> Option<usize> {
        let id = self.active_tab_id.as_ref()?;
        self.tabs.iter().position(|tab| &tab.id == id)
    }

    /// Keep `active_tab_id` pointing at a real tab.
    pub fn normalize_active(&mut self) {
        if self
            .active_tab_id
            .as_ref()
            .is_some_and(|id| self.tabs.iter().any(|tab| &tab.id == id))
        {
            return;
        }
        self.active_tab_id = self.tabs.last().map(|tab| tab.id.clone());
    }
}

#[derive(Debug, Clone)]
pub(crate) struct LeaseState {
    pub lease_id: String,
    pub epoch: u64,
    pub group_id: String,
    pub window_label: String,
    pub mount_id: String,
    pub created_seq: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TransferPhase {
    Preparing,
    Committing,
}

#[derive(Debug, Clone)]
pub(crate) struct TransferState {
    pub id: String,
    pub operation_id: String,
    pub source_window: String,
    pub source_group_id: String,
    pub source_lease_id: String,
    pub source_epoch: u64,
    pub target_window: String,
    pub target_group_id: String,
    pub target_kind: GroupKind,
    pub tab_ids: Vec<String>,
    pub source_active_id: Option<String>,
    pub phase: TransferPhase,
    pub target_mounted: bool,
    pub target_ready_signal: bool,
    pub created_at: u64,
    pub created_target_window: bool,
    pub created_target_group: bool,
    /// For system-close / merge-back transfers the source window is closed
    /// once the commit succeeds.
    pub close_source_on_commit: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OpenQueueState {
    Pending,
    Delivered,
    Expired,
}

#[derive(Debug, Clone)]
pub(crate) struct OpenQueueEntry {
    pub operation_id: String,
    pub request_id: String,
    pub source_window: String,
    pub target_window: String,
    pub target_group_id: String,
    pub resource: OpenResource,
    pub mode: String,
    pub created_at: u64,
    pub state: OpenQueueState,
}

/// Why a layout/download/find action bypasses the `baseRevision` check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RevisionPolicy {
    Exact,
    Ignore,
}

pub(crate) struct SessionState {
    pub epoch: u64,
    pub revision: u64,
    pub groups: Vec<GroupState>,
    pub leases: Vec<LeaseState>,
    pub transfers: Vec<TransferState>,
    pub open_queue: Vec<OpenQueueEntry>,
    /// Non-persisted R06 open-load scheduling claims and the ready queue.
    pub load_schedule: LoadScheduler,
    pub seq: u64,
    pub last_active_group: Option<String>,
    pub last_active_tab: Option<String>,
}

impl SessionState {
    pub fn new() -> Self {
        Self {
            epoch: 1,
            revision: 0,
            groups: Vec::new(),
            leases: Vec::new(),
            transfers: Vec::new(),
            open_queue: Vec::new(),
            load_schedule: LoadScheduler::default(),
            seq: 0,
            last_active_group: None,
            last_active_tab: None,
        }
    }

    pub fn next_seq(&mut self) -> u64 {
        self.seq = self.seq.saturating_add(1);
        self.seq
    }

    pub fn bump(&mut self) -> u64 {
        self.revision = self.revision.saturating_add(1);
        self.revision
    }

    /// Invalidate every live lease/transfer (generation change, exit, restore
    /// of a different profile generation) and advance the epoch.
    pub fn invalidate(&mut self) {
        self.epoch = self.epoch.saturating_add(1);
        self.leases.clear();
        self.transfers.clear();
        self.open_queue.clear();
        self.load_schedule.clear_pending();
    }

    pub fn group(&self, id: &str) -> Option<&GroupState> {
        self.groups.iter().find(|group| group.id == id)
    }

    pub fn group_mut(&mut self, id: &str) -> Option<&mut GroupState> {
        self.groups.iter_mut().find(|group| group.id == id)
    }

    pub fn main_group(&self) -> Option<&GroupState> {
        self.groups
            .iter()
            .find(|group| group.kind == GroupKind::Main)
    }

    pub fn main_group_mut(&mut self) -> Option<&mut GroupState> {
        self.groups
            .iter_mut()
            .find(|group| group.kind == GroupKind::Main)
    }

    pub fn group_for_window(&self, window_label: &str) -> Option<&GroupState> {
        if window_label == MAIN_WINDOW {
            self.main_group()
        } else {
            self.groups
                .iter()
                .find(|group| group.window_label == window_label)
        }
    }

    pub fn group_for_window_mut(&mut self, window_label: &str) -> Option<&mut GroupState> {
        if window_label == MAIN_WINDOW {
            self.main_group_mut()
        } else {
            self.groups
                .iter_mut()
                .find(|group| group.window_label == window_label)
        }
    }

    pub fn create_group(&mut self, kind: GroupKind, window_label: &str) -> String {
        let id = new_id("grp");
        let seq = self.next_seq();
        self.groups.push(GroupState {
            id: id.clone(),
            window_label: window_label.to_string(),
            kind,
            active_tab_id: None,
            tabs: Vec::new(),
            created_seq: seq,
            layout: None,
        });
        self.last_active_group = Some(id.clone());
        id
    }

    pub fn remove_group(&mut self, group_id: &str) {
        self.groups.retain(|group| group.id != group_id);
        self.leases.retain(|lease| lease.group_id != group_id);
        if self.last_active_group.as_deref() == Some(group_id) {
            self.last_active_group = None;
            self.last_active_tab = None;
        }
    }

    pub fn locate_tab(&self, tab_id: &str) -> Option<(usize, usize)> {
        for (group_index, group) in self.groups.iter().enumerate() {
            if let Some(tab_index) = group.tabs.iter().position(|tab| tab.id == tab_id) {
                return Some((group_index, tab_index));
            }
        }
        None
    }

    pub fn tab(&self, tab_id: &str) -> Option<&TabState> {
        let (group_index, tab_index) = self.locate_tab(tab_id)?;
        self.groups[group_index].tabs.get(tab_index)
    }

    pub fn tab_mut(&mut self, tab_id: &str) -> Option<&mut TabState> {
        let (group_index, tab_index) = self.locate_tab(tab_id)?;
        self.groups[group_index].tabs.get_mut(tab_index)
    }

    pub fn tab_window(&self, tab_id: &str) -> Option<String> {
        let (group_index, _) = self.locate_tab(tab_id)?;
        Some(self.groups[group_index].window_label.clone())
    }

    pub fn tab_group_id(&self, tab_id: &str) -> Option<String> {
        let (group_index, _) = self.locate_tab(tab_id)?;
        Some(self.groups[group_index].id.clone())
    }

    pub fn active_group_id(&self) -> Option<String> {
        if let Some(id) = self.last_active_group.as_ref() {
            if self
                .groups
                .iter()
                .any(|group| &group.id == id && !group.tabs.is_empty())
            {
                return Some(id.clone());
            }
        }
        self.groups
            .iter()
            .filter(|group| !group.tabs.is_empty())
            .max_by_key(|group| group.created_seq)
            .map(|group| group.id.clone())
    }

    /// Track the globally last active page for the next checkpoint.
    pub fn touch_active(&mut self, group_id: &str, tab_id: Option<String>) {
        self.last_active_group = Some(group_id.to_string());
        self.last_active_tab = tab_id;
    }

    pub fn group_order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.groups.len()).collect();
        order.sort_by_key(|&index| {
            let group = &self.groups[index];
            let rank = if group.kind == GroupKind::Main { 0 } else { 1 };
            (rank, group.created_seq)
        });
        order
    }

    pub fn active_lease_for(&self, window_label: &str) -> Option<&LeaseState> {
        self.leases
            .iter()
            .filter(|lease| lease.window_label == window_label)
            .max_by_key(|lease| lease.created_seq)
    }

    pub fn lease(&self, lease_id: &str) -> Option<&LeaseState> {
        self.leases.iter().find(|lease| lease.lease_id == lease_id)
    }

    /// The transfer locking `tab_id`, if any.
    pub fn transfer_locking(&self, tab_id: &str) -> Option<&TransferState> {
        self.transfers
            .iter()
            .find(|transfer| transfer.tab_ids.iter().any(|id| id == tab_id))
    }

    /// The pending transfer whose target is this window.
    pub fn transfer_targeting(&self, window_label: &str) -> Option<&TransferState> {
        self.transfers
            .iter()
            .find(|transfer| transfer.target_window == window_label)
    }

    pub fn transfer(&self, transfer_id: &str) -> Option<&TransferState> {
        self.transfers
            .iter()
            .find(|transfer| transfer.id == transfer_id)
    }

    /// Build the next working checkpoint generation from the current groups.
    pub fn build_working_checkpoint(&self, generation: u64, clean_exit: bool) -> WorkingCheckpoint {
        let active_group_id = self.active_group_id();
        let mut active_tab_id: Option<String> = None;
        let mut last_group_id: Option<String> = None;
        let mut groups: Vec<CheckpointGroup> = Vec::new();
        for index in self.group_order() {
            let group = &self.groups[index];
            let mut entries: Vec<CheckpointTab> = Vec::new();
            for tab in &group.tabs {
                if let Some(entry) = checkpoint_tab(tab) {
                    entries.push(entry);
                }
            }
            if entries.is_empty() {
                continue;
            }
            if active_group_id.as_deref() == Some(group.id.as_str()) {
                last_group_id = Some(group.id.clone());
                let active = group.active_tab();
                active_tab_id = active
                    .filter(|tab| checkpoint_tab(tab).is_some())
                    .map(|tab| tab.id.clone());
            }
            groups.push(CheckpointGroup {
                id: group.id.clone(),
                active_id: group.active_tab_id.clone(),
                tabs: entries,
            });
        }
        if last_group_id.is_none() {
            last_group_id = groups
                .last()
                .filter(|_| active_group_id.is_none())
                .map(|group| group.id.clone());
        }
        WorkingCheckpoint {
            generation,
            clean_exit,
            groups,
            last_group_id,
            active_tab_id,
        }
    }

    /// Find an existing local tab matching a canonical path (and identity when
    /// both sides know it). Used for `request_open(local)` reuse.
    pub fn find_local_tab(
        &self,
        canonical_path: &str,
        identity_key: Option<&str>,
        source: Option<&str>,
    ) -> Option<(String, String)> {
        for group in &self.groups {
            for tab in &group.tabs {
                let Some(local) = tab.local.as_ref() else {
                    continue;
                };
                if local.canonical_path != canonical_path
                    || source.is_some_and(|source| local.source != source)
                {
                    continue;
                }
                let identity_ok = identity_key
                    .is_none_or(|incoming| local.identity_key.as_deref() == Some(incoming));
                if identity_ok {
                    return Some((group.window_label.clone(), tab.id.clone()));
                }
            }
        }
        None
    }
}

/// Convert one tab into a checkpoint entry. Blank tabs return `None`; the
/// caller decides whether the tab is a restorable GET page, a local file
/// reference or an explicitly unrestorable entry (never storing sensitive URLs).

pub(crate) fn apply_layout(
    group: &mut GroupState,
    action: &LayoutAction,
) -> Result<(), BrowserError> {
    if !action.rect.is_valid() {
        return Err(BrowserError::new(ErrorCode::PolicyDenied, false).detail("layout-rect"));
    }
    if action.layout_seq <= group.layout.as_ref().map(|state| state.seq).unwrap_or(0) {
        return Ok(());
    }
    group.layout = Some(LayoutState {
        rect: action.rect.clone(),
        visible: action.visible,
        seq: action.layout_seq,
    });
    Ok(())
}

/// Compute the new active tab after closing the tab at `closed_index`.
pub(crate) fn successor_after_close(
    tabs: &[TabState],
    closed_index: usize,
    active_tab_id: Option<&str>,
) -> Option<String> {
    let was_active =
        active_tab_id.is_some_and(|id| tabs.get(closed_index).is_some_and(|tab| tab.id == id));
    let remaining: Vec<&TabState> = tabs
        .iter()
        .enumerate()
        .filter(|(index, _)| *index != closed_index)
        .map(|(_, tab)| tab)
        .collect();
    if remaining.is_empty() {
        return None;
    }
    if !was_active {
        if let Some(active) = active_tab_id {
            if remaining.iter().any(|tab| tab.id == active) {
                return Some(active.to_string());
            }
        }
    }
    // Closing the active tab selects the tab at the same position, or the
    // previous (now last) tab when closing the last one.
    let next_index = closed_index.min(remaining.len() - 1);
    Some(remaining[next_index].id.clone())
}

#[cfg(test)]
mod tests;

/// Group ids must be safe opaque tokens (generated by Core or accepted from
/// a trusted shell for idempotent remounts).
pub(crate) fn valid_group_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
}
