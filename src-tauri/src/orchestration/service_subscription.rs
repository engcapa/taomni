//! The window's private capabilities are never read from a worker grant.
use super::*;
use crate::orchestration::{local_ocr, personal_mail, wsl_inventory};

#[cfg(unix)]
fn owner_subscription_lost() -> OrchestrationError {
    OrchestrationError::new(ErrorCode::ScopeDenied, false, "orch.error.scopeDenied")
}

impl OrchestrationService {
    #[cfg(unix)]
    pub(in crate::orchestration) fn with_owner_subscription<T>(
        &self,
        id: &str,
        action: impl FnOnce() -> Result<T, OrchestrationError>,
    ) -> Result<T, OrchestrationError> {
        let subscriptions = self
            .subscriptions
            .lock()
            .map_err(|_| owner_subscription_lost())?;
        if !subscriptions.get(id).is_some_and(|s| {
            s.subscription_id == id && s.window_label == "main" && s.generation == self.generation
        }) {
            return Err(owner_subscription_lost());
        }
        action()
    }

    pub fn subscribe(
        &self,
        window_label: impl Into<String>,
    ) -> Result<SubscriptionSnapshot, OrchestrationError> {
        let label = window_label.into();
        if self.is_frozen() {
            let issue = if label == "main" {
                self.startup_error
            } else {
                None
            };
            return Err(OrchestrationError::new(
                ErrorCode::RuntimeUnavailable,
                false,
                issue.unwrap_or("orch.error.runtimeUnavailable"),
            ));
        }
        // Read installed metadata before the writer. Never start a host
        // merely to decide whether to offer the personal lookup.
        let personal_mail = label == "main" && personal_mail::advertised(self);
        let personal_draft = personal_mail && personal_mail::draft_available(self);
        let personal_calendar = personal_mail && personal_mail::device_available(self);
        let ocr = label == "main" && local_ocr::advertised(self);
        let wsl = label == "main"
            && self.is_primary_writer()
            && !self.is_vault_locked()
            && wsl_inventory::available();
        let sub_id = format!("sub-{}", Uuid::new_v4().simple());
        let store = self.store_guard().map_err(|err| {
            if let Some(key) = startup_guidance(&err.message_key, cfg!(windows)) {
                OrchestrationError::new(
                    ErrorCode::RuntimeUnavailable,
                    false,
                    if label == "main" {
                        key
                    } else {
                        "orch.error.runtimeUnavailable"
                    },
                )
            } else {
                err
            }
        })?;
        let mut snapshot = store.build_snapshot_for_window(
            sub_id.clone(),
            &label,
            !self.read_only && !self.is_vault_locked(),
        )?;
        #[cfg(unix)]
        if label == "main" && self.is_primary_writer() && !self.read_only && !self.is_vault_locked()
        {
            snapshot.capabilities.push("session.devBrowser".into());
            #[cfg(target_os = "linux")]
            {
                snapshot.capabilities.push("notes.ownerWrite".into());
                snapshot.capabilities.push("notes.ownerVersion".into());
            }
        }
        snapshot.settings["personalMail"] = json!(personal_mail && !self.is_vault_locked());
        snapshot.settings["personalDraft"] = json!(personal_draft && !self.is_vault_locked());
        snapshot.settings["personalCalendar"] = json!(personal_calendar && !self.is_vault_locked());
        snapshot.settings["personalOcr"] = json!(ocr && !self.is_vault_locked());
        snapshot.settings["wslInventory"] = json!(wsl && !self.is_vault_locked());
        if let Ok(mut subs) = self.subscriptions.lock() {
            subs.insert(
                sub_id.clone(),
                SubscriptionHandle {
                    subscription_id: sub_id,
                    window_label: label,
                    generation: self.generation.clone(),
                },
            );
        }
        Ok(snapshot)
    }

    pub fn unsubscribe_window(&self, id: &str, window: &str) -> bool {
        let Ok(mut subs) = self.subscriptions.lock() else {
            return false;
        };
        if subs.get(id).is_some_and(|s| s.window_label == window) {
            subs.remove(id);
            true
        } else {
            false
        }
    }

    pub fn unsubscribe(&self, subscription_id: &str) -> bool {
        self.subscriptions
            .lock()
            .map(|mut subs| subs.remove(subscription_id).is_some())
            .unwrap_or(false)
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
