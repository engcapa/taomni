//! The window's private capabilities are never read from a worker grant.
use super::*;
use crate::orchestration::{local_ocr, personal_mail, wsl_inventory};

// A pending review is neither a public capability nor part of a snapshot.
// Removing the original subscription drops it, even after a renderer restart.
pub(super) struct Active {
    handle: SubscriptionHandle,
    media: Option<MediaAccess>,
    race_review_epoch: Option<u64>,
    winner_review: Option<crate::orchestration::artifact_retirement::WinnerReview>,
    #[cfg(unix)]
    ofs_review: Option<crate::orchestration::artifact_retirement::OfsReview>,
    #[cfg(unix)]
    ref_review: Option<crate::orchestration::artifact_retirement::RefReview>,
    activation: crate::orchestration::plugin_activation::Pending,
    serial: crate::orchestration::serial_inventory::Pending,
    interface: crate::orchestration::interface_inventory::Pending,
}

/// The exact main handle is pinned until the caller's SQLite transaction
/// has ended. OFS and REF expose distinct, independently scoped slots.
#[cfg(unix)]
pub(in crate::orchestration) struct OfsSubscriptionGuard<'a> {
    records: std::sync::MutexGuard<'a, HashMap<String, Active>>,
    id: String,
}
#[cfg(unix)]
impl OfsSubscriptionGuard<'_> {
    pub(in crate::orchestration) fn with_slot<T>(
        &mut self,
        action: impl FnOnce(&mut Option<crate::orchestration::artifact_retirement::OfsReview>) -> T,
    ) -> Result<T, OrchestrationError> {
        let record = self
            .records
            .get_mut(&self.id)
            .ok_or_else(owner_subscription_lost)?;
        Ok(action(&mut record.ofs_review))
    }

    pub(in crate::orchestration) fn with_ref_slot<T>(
        &mut self,
        action: impl FnOnce(&mut Option<crate::orchestration::artifact_retirement::RefReview>) -> T,
    ) -> Result<T, OrchestrationError> {
        let record = self
            .records
            .get_mut(&self.id)
            .ok_or_else(owner_subscription_lost)?;
        Ok(action(&mut record.ref_review))
    }
}

// A same-session module change can update just that module's capability.
// Neither the query nor unlocking can move this window into a new epoch.
struct MediaAccess {
    epoch: u64,
    png: bool,
    voice: bool,
}

fn owner_subscription_lost() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::ScopeDenied, false, "orch.error.scopeDenied")
}

impl OrchestrationService {
    // A module change invalidates just its own private view. Reading this
    // projection cannot create, replace or subscribe an event receiver.
    pub(crate) fn private_availability(
        &self,
        label: &str,
        generation: &str,
        subscription: &str,
        module: &str,
    ) -> Result<serde_json::Value, OrchestrationError> {
        const COMMAND: &str = "orchestration_private_availability";
        if label != "main"
            || generation != self.generation()
            || !self.is_primary_writer()
            || self.is_read_only()
        {
            return Err(owner_subscription_lost());
        }
        let epoch = self.capture_request_epoch(COMMAND)?;
        self.with_owner_subscription(subscription, || Ok(()))?;
        let (enabled, draft, calendar) = match module {
            "mail" => {
                let enabled = personal_mail::advertised(self);
                (
                    enabled,
                    enabled && personal_mail::draft_available(self),
                    enabled && personal_mail::device_available(self),
                )
            }
            "screenshot" => (local_ocr::advertised(self), false, false),
            "ai-voice-local" => (
                crate::orchestration::local_voice::advertised(self),
                false,
                false,
            ),
            _ => return Err(owner_subscription_lost()),
        };
        let _gate = self.authority_guard(COMMAND, epoch)?;
        let result = self.with_owner_record(subscription, |record| {
            if matches!(module, "screenshot" | "ai-voice-local") {
                let media = record
                    .media
                    .as_mut()
                    .filter(|p| p.epoch == epoch)
                    .ok_or_else(owner_subscription_lost)?;
                if module == "screenshot" {
                    media.png = enabled;
                } else {
                    media.voice = enabled;
                }
            }
            let mut result = json!({
                "generation":generation, "subscriptionId":subscription, "module":module,
                "enabled":enabled, "draft":draft, "calendar":calendar
            });
            if module == "screenshot" && enabled && local_ocr::region_available() {
                result["region"] = json!(true);
            }
            Ok(result)
        })?;
        // No subscription map lock while cancelling the decoder. The gate
        // still excludes re-enabling or registering a new job in this gap.
        if module == "ai-voice-local" && !enabled {
            self.local_voice.unsubscribe(subscription);
        }
        Ok(result)
    }

    pub(in crate::orchestration) fn with_owner_subscription<T>(
        &self,
        id: &str,
        action: impl FnOnce() -> Result<T, OrchestrationError>,
    ) -> Result<T, OrchestrationError> {
        self.with_owner_record(id, |_| action())
    }

    /// A purely local owner-ticket transition may retain the exact main
    /// handle through its SQLite COMMIT. This does not grant race/winner
    /// authority. Acquire only after SQLite writer and authority guard.
    #[cfg(unix)]
    pub(in crate::orchestration) fn owner_subscription_guard<'a>(
        &'a self,
        id: &str,
    ) -> Result<OfsSubscriptionGuard<'a>, OrchestrationError> {
        let records = self
            .subscriptions
            .lock()
            .map_err(|_| owner_subscription_lost())?;
        let record = records.get(id).ok_or_else(owner_subscription_lost)?;
        self.check_owner_handle(id, record)?;
        Ok(OfsSubscriptionGuard {
            records,
            id: id.into(),
        })
    }

    pub(in crate::orchestration) fn check_race_review(
        &self,
        id: &str,
        epoch: u64,
    ) -> Result<(), OrchestrationError> {
        self.with_winner_review(id, epoch, |_| Ok(()))
    }

    pub(in crate::orchestration) fn with_winner_review<T>(
        &self,
        id: &str,
        epoch: u64,
        action: impl FnOnce(
            &mut Option<crate::orchestration::artifact_retirement::WinnerReview>,
        ) -> Result<T, OrchestrationError>,
    ) -> Result<T, OrchestrationError> {
        self.with_owner_record(id, |record| {
            self.check_winner_epoch(record, epoch)?;
            action(&mut record.winner_review)
        })
    }

    fn check_winner_epoch(&self, record: &Active, epoch: u64) -> Result<(), OrchestrationError> {
        if record.race_review_epoch != Some(epoch)
            || self.is_vault_locked()
            || self.vault_epoch() != epoch
            || self.is_frozen()
            || !self.is_primary_writer()
            || self.is_read_only()
        {
            return Err(owner_subscription_lost());
        }
        Ok(())
    }

    /// A short durable receipt transition must not release the subscription
    /// between the staged SQLite mutation and COMMIT. Acquisition order is
    /// SQLite writer, Vault epoch guard, then subscription. No subprocess I/O.
    pub(in crate::orchestration) fn winner_subscription_guard<'a>(
        &'a self,
        id: &str,
        epoch: u64,
    ) -> Result<impl Drop + use<'a>, OrchestrationError> {
        let records = self
            .subscriptions
            .lock()
            .map_err(|_| owner_subscription_lost())?;
        let record = records.get(id).ok_or_else(owner_subscription_lost)?;
        self.check_owner_handle(id, record)?;
        self.check_winner_epoch(record, epoch)?;
        Ok(records)
    }

    #[cfg(test)]
    pub(in crate::orchestration) fn winner_commit_gates_locked(&self) -> bool {
        use std::sync::TryLockError::WouldBlock;
        matches!(self.authority_gate.try_lock(), Err(WouldBlock))
            && matches!(self.subscriptions.try_lock(), Err(WouldBlock))
    }

    pub(in crate::orchestration) fn with_png_subscription<T>(
        &self,
        id: &str,
        epoch: u64,
        action: impl FnOnce() -> Result<T, OrchestrationError>,
    ) -> Result<T, OrchestrationError> {
        self.with_media_subscription(id, epoch, |media| media.png, action)
    }

    pub(in crate::orchestration) fn with_voice_subscription<T>(
        &self,
        id: &str,
        epoch: u64,
        action: impl FnOnce() -> Result<T, OrchestrationError>,
    ) -> Result<T, OrchestrationError> {
        self.with_media_subscription(id, epoch, |media| media.voice, action)
    }

    fn with_media_subscription<T>(
        &self,
        id: &str,
        epoch: u64,
        enabled: impl FnOnce(&MediaAccess) -> bool,
        action: impl FnOnce() -> Result<T, OrchestrationError>,
    ) -> Result<T, OrchestrationError> {
        self.with_owner_record(id, |record| {
            if self.is_vault_locked()
                || self.vault_epoch() != epoch
                || !record
                    .media
                    .as_ref()
                    .is_some_and(|media| media.epoch == epoch && enabled(media))
            {
                return Err(owner_subscription_lost());
            }
            action()
        })
    }

    pub(in crate::orchestration) fn with_owner_activation<T>(
        &self,
        id: &str,
        action: impl FnOnce(
            &mut crate::orchestration::plugin_activation::Pending,
        ) -> Result<T, OrchestrationError>,
    ) -> Result<T, OrchestrationError> {
        self.with_owner_record(id, |record| action(&mut record.activation))
    }

    pub(in crate::orchestration) fn with_owner_serial<T>(
        &self,
        id: &str,
        action: impl FnOnce(
            &mut crate::orchestration::serial_inventory::Pending,
        ) -> Result<T, OrchestrationError>,
    ) -> Result<T, OrchestrationError> {
        self.with_owner_record(id, |record| action(&mut record.serial))
    }

    pub(in crate::orchestration) fn with_owner_interface<T>(
        &self,
        id: &str,
        action: impl FnOnce(
            &mut crate::orchestration::interface_inventory::Pending,
        ) -> Result<T, OrchestrationError>,
    ) -> Result<T, OrchestrationError> {
        self.with_owner_record(id, |record| action(&mut record.interface))
    }

    fn with_owner_record<T>(
        &self,
        id: &str,
        action: impl FnOnce(&mut Active) -> Result<T, OrchestrationError>,
    ) -> Result<T, OrchestrationError> {
        let mut subscriptions = self
            .subscriptions
            .lock()
            .map_err(|_| owner_subscription_lost())?;
        let current = subscriptions
            .get_mut(id)
            .ok_or_else(owner_subscription_lost)?;
        self.check_owner_handle(id, current)?;
        action(current)
    }

    fn check_owner_handle(&self, id: &str, current: &Active) -> Result<(), OrchestrationError> {
        let handle = &current.handle;
        if handle.subscription_id != id
            || handle.window_label != "main"
            || handle.generation != self.generation
        {
            return Err(owner_subscription_lost());
        }
        Ok(())
    }

    /// Start buffering before taking the snapshot. Otherwise a commit between
    /// returning the snapshot and creating the receiver has no observer.
    pub(crate) fn subscribe_with_events(
        &self,
        label: &str,
    ) -> Result<
        (
            SubscriptionSnapshot,
            broadcast::Receiver<OrchestrationEvent>,
        ),
        OrchestrationError,
    > {
        let receiver = self.event_receiver();
        self.subscribe(label).map(|snapshot| (snapshot, receiver))
    }

    pub fn subscribe(
        &self,
        window_label: impl Into<String>,
    ) -> Result<SubscriptionSnapshot, OrchestrationError> {
        // Capture lock state and epoch together before inspecting modules or
        // waiting on the store. Unlock alone does not increment the epoch.
        let requested = self.request_authority.load(Ordering::Acquire);
        let label = window_label.into();
        if self.is_frozen() {
            return Err(startup::unavailable(&label, self.startup_error));
        }
        // Read installed metadata before the writer. Never start a host
        // merely to decide whether to offer the personal lookup.
        let personal_mail = label == "main" && personal_mail::advertised(self);
        let personal_draft = personal_mail && personal_mail::draft_available(self);
        let personal_calendar = personal_mail && personal_mail::device_available(self);
        let ocr = label == "main" && local_ocr::advertised(self);
        let voice = label == "main" && crate::orchestration::local_voice::advertised(self);
        let workbook = label == "main" && crate::orchestration::local_workbook::advertised(self);
        let wsl = label == "main"
            && self.is_primary_writer()
            && !self.is_vault_locked()
            && wsl_inventory::available();
        let sub_id = format!("sub-{}", Uuid::new_v4().simple());
        let store = self
            .store_guard()
            .map_err(|err| startup::subscription_failure(&label, err, cfg!(windows)))?;
        let slot_epoch = requested & !VAULT_LOCKED_BIT;
        let mut snapshot = store.build_snapshot_for_window(
            sub_id,
            &label,
            !self.read_only && requested & VAULT_LOCKED_BIT == 0 && !self.is_vault_locked(),
        )?;
        if label == "main"
            && !self.read_only
            && !self.is_vault_locked()
            && self.vault_epoch() == slot_epoch
        {
            // A corrupt optional setting must not hide the stop and recovery controls.
            if crate::orchestration::dispatch_cmd::task_gate::project(
                &store,
                &mut snapshot.tasks,
                self.instance_id(),
                slot_epoch,
            )
            .is_ok()
            {
                snapshot.capabilities.push("gate.create".into());
            }
            if let Ok(review) = store.slot_review(self.instance_id(), slot_epoch) {
                snapshot.settings["slotReview"] = review;
            }
        }
        if label == "main" && self.is_primary_writer() && !self.read_only && !self.is_vault_locked()
        {
            snapshot.capabilities.push("clipboard.taskReference".into());
            snapshot.capabilities.push("history.compare".into());
            snapshot.capabilities.push("history.sources".into());
            snapshot.capabilities.push("plugin.calculatorRates".into());
            if crate::plugin::current_platform() != "unsupported" {
                snapshot.capabilities.push("plugin.ownerActivation".into());
                // A client paired with an earlier Core must not present the
                // new target. The owner and signed installation are checked
                // independently by the activation command.
                snapshot
                    .capabilities
                    .push("plugin.ownerVisioActivation".into());
                snapshot
                    .capabilities
                    .push("plugin.ownerWordActivation".into());
                snapshot
                    .capabilities
                    .push("plugin.ownerPptActivation".into());
                // Advertises the review protocol only. The native launch mode,
                // renderer activity and data lease are checked independently.
                snapshot.capabilities.push("plugin.ownerImageReview".into());
                snapshot.capabilities.push("plugin.ownerWordReview".into());
                snapshot.capabilities.push("plugin.ownerPptReview".into());
                snapshot.capabilities.push("plugin.ownerVisioReview".into());
                snapshot.capabilities.push("plugin.ownerPdfReview".into());
            }
            #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
            snapshot.capabilities.push("provider.clineAcpProbe".into());
        }
        #[cfg(unix)]
        if label == "main" && self.is_primary_writer() && !self.read_only && !self.is_vault_locked()
        {
            snapshot.capabilities.push("session.devBrowser".into());
            snapshot.capabilities.push("session.copyPublic".into());
            snapshot.capabilities.push("sqlite.ownerReceipt".into());
            snapshot.capabilities.push("fs.limitListing".into());
            #[cfg(target_os = "linux")]
            {
                snapshot.capabilities.push("notification.taskStatus".into());
                snapshot.capabilities.push("notes.ownerWrite".into());
                snapshot.capabilities.push("notes.ownerVersion".into());
                snapshot.capabilities.push("notes.ownerHistory".into());
                snapshot.capabilities.push("notes.ownerRedo".into());
                snapshot.capabilities.push("notes.ownerRetained".into());
            }
        }
        snapshot.settings["ownerWorkbook"] = json!(workbook && !self.is_vault_locked());
        snapshot.settings["ownerWordTable"] = json!(workbook && !self.is_vault_locked());
        snapshot.settings["ownerCsvRange"] = json!(workbook && !self.is_vault_locked());
        snapshot.settings["ownerFilePair"] = json!(
            workbook
                && !self.is_vault_locked()
                && crate::orchestration::local_workbook::supports_pair()
        );
        snapshot.settings["personalVoice"] = json!(voice && !self.is_vault_locked());
        snapshot.settings["personalMail"] = json!(personal_mail && !self.is_vault_locked());
        snapshot.settings["personalDraft"] = json!(personal_draft && !self.is_vault_locked());
        snapshot.settings["personalCalendar"] = json!(personal_calendar && !self.is_vault_locked());
        snapshot.settings["personalOcr"] = json!(ocr && !self.is_vault_locked());
        snapshot.settings["personalRegion"] =
            json!(ocr && !self.is_vault_locked() && local_ocr::region_available());
        snapshot.settings["wslInventory"] = json!(wsl && !self.is_vault_locked());
        snapshot.settings["serialInventory"] = json!(
            crate::orchestration::serial_inventory::advertised(self, &label)
        );
        snapshot.settings["interfaceSummary"] = json!(
            crate::orchestration::interface_inventory::advertised(self, &label)
        );
        drop(store);
        self.publish_subscription(requested, snapshot)
    }

    fn publish_subscription(
        &self,
        requested: u64,
        snapshot: SubscriptionSnapshot,
    ) -> Result<SubscriptionSnapshot, OrchestrationError> {
        // Use the same short gate as lock, unlock and shutdown. No profile
        // reads, store access or host calls while publishing the handle.
        let _gate = self
            .authority_gate
            .lock()
            .map_err(|_| owner_subscription_lost())?;
        if self.is_frozen() {
            return Err(startup::unavailable(
                &snapshot.window_label,
                self.startup_error,
            ));
        }
        if snapshot.window_label == "main"
            && self.request_authority.load(Ordering::Acquire) != requested
        {
            return Err(OrchestrationError::new(
                ErrorCode::VaultLocked,
                true,
                "orch.error.vaultEpochChanged",
            ));
        }
        let owner = snapshot.window_label == "main"
            && requested & VAULT_LOCKED_BIT == 0
            && self.is_primary_writer()
            && !self.is_read_only();
        let media = owner.then(|| MediaAccess {
            epoch: requested,
            png: snapshot.settings["personalOcr"] == true,
            voice: snapshot.settings["personalVoice"] == true,
        });
        let race_review_epoch = (owner
            && snapshot.generation == self.generation
            && ["run.tools", "race.select"]
                .iter()
                .all(|cap| snapshot.capabilities.iter().any(|v| v == *cap)))
        .then_some(requested);
        let mut snapshot = snapshot;
        snapshot.capabilities.retain(|cap| {
            !matches!(
                cap.as_str(),
                "race.compareArtifact"
                    | "race.reviewBranch"
                    | "race.inspectFiles"
                    | "race.previewCommit"
                    | "race.saveCommit"
                    | "race.checkBranchResult"
            )
        });
        if race_review_epoch.is_some() {
            snapshot.capabilities.push("race.compareArtifact".into());
            snapshot.capabilities.push("race.reviewBranch".into());
            snapshot.capabilities.push("race.inspectFiles".into());
            snapshot.capabilities.push("race.previewCommit".into());
            snapshot.capabilities.push("race.saveCommit".into());
            snapshot.capabilities.push("race.checkBranchResult".into());
        }
        let handle = SubscriptionHandle {
            subscription_id: snapshot.subscription_id.clone(),
            window_label: snapshot.window_label.clone(),
            generation: self.generation.clone(),
        };
        let mut subscriptions = self
            .subscriptions
            .lock()
            .map_err(|_| owner_subscription_lost())?;
        subscriptions.insert(
            handle.subscription_id.clone(),
            Active {
                handle,
                media,
                race_review_epoch,
                winner_review: None,
                #[cfg(unix)]
                ofs_review: None,
                #[cfg(unix)]
                ref_review: None,
                activation: Default::default(),
                serial: Default::default(),
                interface: Default::default(),
            },
        );
        Ok(snapshot)
    }

    pub fn unsubscribe_window(&self, id: &str, window: &str) -> bool {
        let Ok(mut subs) = self.subscriptions.lock() else {
            return false;
        };
        if subs
            .get(id)
            .is_some_and(|s| s.handle.window_label == window)
        {
            subs.remove(id);
            drop(subs);
            self.history_groups.unsubscribe(id);
            self.local_ocr.unsubscribe(id);
            self.local_voice.unsubscribe(id);
            self.plugin_rates.unsubscribe(id);
            self.desktop_actions.notifications.unsubscribe(id);
            self.cline_probe.unsubscribe(id);
            #[cfg(unix)]
            self.worker_sessions.unsubscribe_public_copy(id);
            #[cfg(target_os = "linux")]
            self.worker_sessions.unsubscribe_selected(id);
            true
        } else {
            false
        }
    }

    pub fn unsubscribe(&self, subscription_id: &str) -> bool {
        let removed = self
            .subscriptions
            .lock()
            .map(|mut subs| subs.remove(subscription_id).is_some())
            .unwrap_or(false);
        if removed {
            self.history_groups.unsubscribe(subscription_id);
            self.local_ocr.unsubscribe(subscription_id);
            self.local_voice.unsubscribe(subscription_id);
            self.plugin_rates.unsubscribe(subscription_id);
            self.desktop_actions
                .notifications
                .unsubscribe(subscription_id);
            self.cline_probe.unsubscribe(subscription_id);
            #[cfg(unix)]
            self.worker_sessions
                .unsubscribe_public_copy(subscription_id);
            #[cfg(target_os = "linux")]
            self.worker_sessions.unsubscribe_selected(subscription_id);
        }
        removed
    }

    pub fn has_subscription(&self, subscription_id: &str) -> bool {
        self.subscriptions
            .lock()
            .map(|subs| subs.contains_key(subscription_id))
            .unwrap_or(false)
    }

    pub fn event_receiver(&self) -> broadcast::Receiver<OrchestrationEvent> {
        self.events_tx.subscribe()
    }
}

impl OrchestrationEvent {
    /// Global Tauri listeners can also observe a targeted notification. The
    /// authorized delta is the only place to disclose action types and bodies.
    pub(crate) fn notification_kind(&self) -> &'static str {
        if self.event_type == "budget.warning_80" {
            "budget.warning_80"
        } else {
            "projection.invalidated"
        }
    }

    pub(crate) fn follows_snapshot(&self, generation: &str, watermark: u64) -> bool {
        self.generation == generation && self.seq.parse::<u64>().is_ok_and(|seq| seq > watermark)
    }
}

#[cfg(test)]
#[path = "subscription_publication_tests.rs"]
mod publication_tests;
