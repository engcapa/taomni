//! Consent is profile-wide and independent of Browser identities. A grant
//! still requires a real delivery, the active signed frontend, a fresh
//! request, and the original native window before and after review.
use super::{Lease, LocalSource, Owner, Result, Selection, new_token, policy, stale};
use crate::{
    plugin::{MailActor, PluginRegistry},
    viewer::{
        delivered_attachment,
        local_html::{PreviewAccessError, pending::LocalGrantSummary, validate_entry},
    },
};
use serde::Serialize;
use std::{
    collections::HashMap,
    path::Path,
    time::{Duration, Instant},
};

mod handoff;
mod storage;
use storage::{Saved, Store};
mod revoke;
pub(crate) use revoke::{MailCleanup, Permission};
#[cfg(test)]
mod tests;

const MAIL: LocalSource = LocalSource::MailAttachment;
const TIMEOUT: Duration = Duration::from_secs(120);
const REPLAY: Duration = Duration::from_secs(300);
const MAX_RECENT: usize = 1024;

fn storage_error() -> PreviewAccessError {
    policy("mail-permission-storage")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Allow {
    Once,
    Session,
    Persistent,
}

pub(crate) struct MailRequest<'a> {
    pub target: &'a Lease,
    pub caller: &'a str,
    pub path: &'a str,
    pub request_id: &'a str,
}

#[derive(Default)]
pub(super) struct Book {
    session: Option<Saved>,
    updates: Option<tokio::sync::watch::Sender<()>>,
    pending: Option<(String, Instant)>,
    recent: HashMap<String, Instant>,
    revision: String,
}

impl Book {
    fn scope(&self, saved: &Saved) -> Option<Allow> {
        if saved.allowed {
            Some(Allow::Persistent)
        } else if self.session.as_ref() == Some(saved) {
            Some(Allow::Session)
        } else {
            None
        }
    }

    fn prune(&mut self, now: Instant) {
        self.recent.retain(|_, expires| *expires > now);
        if self
            .pending
            .as_ref()
            .is_some_and(|(_, expires)| *expires <= now)
        {
            self.pending = None;
        }
    }

    fn begin(&mut self, request_id: &str, now: Instant) -> Result<String> {
        self.prune(now);
        if self.recent.contains_key(request_id) {
            return Err(stale("mail-request-consumed"));
        }
        if self.pending.is_some() || self.recent.len() >= MAX_RECENT {
            return Err(policy("mail-approval-pending"));
        }
        self.recent.insert(request_id.to_owned(), now + REPLAY);
        let ticket = new_token();
        self.pending = Some((ticket.clone(), now + TIMEOUT));
        self.changed();
        Ok(ticket)
    }

    pub(super) fn interrupt(&mut self) {
        self.pending = None;
        self.changed();
    }

    fn changed(&mut self) {
        self.revision = new_token();
        if let Some(updates) = &self.updates {
            updates.send_replace(());
        }
    }

    fn valid(&self, ticket: &str) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|(token, until)| token == ticket && *until > Instant::now())
    }
}

/// Only this module can construct a reviewed file binding. Ordinary Core
/// selections cannot supply a fingerprint in place of consent.
pub(super) struct ApprovedFile<'a>(&'a str);

impl<'a> ApprovedFile<'a> {
    pub(super) fn fingerprint(self) -> &'a str {
        self.0
    }
}

struct Review<'a> {
    owner: &'a Owner,
    ticket: String,
    actor: MailActor,
    saved: Saved,
    scope: Option<Allow>,
    expected: String,
}

impl Drop for Review<'_> {
    fn drop(&mut self) {
        let mut state = self.owner.lifecycle();
        if state
            .mail
            .pending
            .as_ref()
            .is_some_and(|(token, _)| *token == self.ticket)
        {
            state.mail.interrupt();
        }
    }
}

fn fingerprint(path: &str) -> Result<String> {
    let file = validate_entry(path, MAIL)?;
    if !delivered_attachment(&file.canonical_path, &file.identity) {
        return Err(policy("attachment-delivery-required"));
    }
    Ok(file.module_fingerprint())
}

impl Owner {
    /// Subscribers get a coalescible wakeup, never a file or permission.
    /// Do not invoke the shell while holding a plugin or lifecycle lock.
    pub(crate) fn watch_mail(&self) -> tokio::sync::watch::Receiver<()> {
        self.lifecycle()
            .mail
            .updates
            .get_or_insert_with(|| tokio::sync::watch::channel(()).0)
            .subscribe()
    }

    /// The caller is authenticated by the native window adapter. It supplies
    /// a liveness check tied to that window instance, never a renderer flag.
    pub(crate) fn mail_grant(
        &self,
        data: &Path,
        plugins: &PluginRegistry,
        request: MailRequest<'_>,
        current: impl Fn() -> bool,
        approve: impl FnOnce(&dyn Fn() -> bool) -> Option<Allow>,
    ) -> Result<LocalGrantSummary> {
        if request.target.label != "main"
            || request.caller != request.target.label
            || request.request_id.is_empty()
            || request.request_id.len() > 128
            || request.request_id.chars().any(char::is_control)
            || !current()
        {
            return Err(policy("mail-request"));
        }
        self.lifecycle().verify(request.target)?;
        let expected = fingerprint(request.path)?;
        let review = plugins
            .with_mail_html(|actor| -> Result<_> {
                let disk = Store::acquire(data, &self.generation)?;
                let mut state = self.lifecycle();
                state.verify(request.target)?;
                let ticket = state.mail.begin(request.request_id, Instant::now())?;
                Ok(Review {
                    owner: self,
                    ticket,
                    actor,
                    expected,
                    scope: state.mail.scope(disk.saved()),
                    saved: disk.saved().clone(),
                })
            })
            .ok_or_else(|| policy("mail-registration"))??;

        // No lifecycle, profile, package or file lock survives into the UI.
        // The duration chooser is a separate dialog. Recheck the original
        // ticket before either prompt so a stale first response cannot start
        // another interaction after a revoke, lock or file replacement.
        let can_prompt = || {
            if !current() || !fingerprint(request.path).is_ok_and(|file| file == review.expected) {
                return false;
            }
            let state = self.lifecycle();
            state.verify(request.target).is_ok() && state.mail.valid(&review.ticket)
        };
        let choice = match review.scope {
            Some(scope) => scope,
            None => approve(&can_prompt).ok_or_else(|| policy("mail-approval-denied"))?,
        };
        if !current() || fingerprint(request.path)? != review.expected {
            return Err(stale("mail-request-changed"));
        }
        plugins
            .with_mail_html(|actor| {
                if !review.actor.same_activation(&actor) {
                    return Err(stale("mail-registration-changed"));
                }
                self.issue_mail(data, &request, &review, choice, &current)
            })
            .ok_or_else(|| policy("mail-registration"))?
    }

    fn issue_mail(
        &self,
        data: &Path,
        request: &MailRequest<'_>,
        review: &Review<'_>,
        choice: Allow,
        current: &impl Fn() -> bool,
    ) -> Result<LocalGrantSummary> {
        let disk = Store::acquire(data, &self.generation)?;
        if disk.saved() != &review.saved || !self.lifecycle().mail.valid(&review.ticket) {
            return Err(stale("mail-review-expired"));
        }
        let persist = (review.scope.is_none() && choice == Allow::Persistent)
            .then(|| disk.stage(true))
            .transpose()?;
        let receipt = self.authorize_selection(
            request.target,
            Selection {
                path: request.path,
                source: MAIL,
                read_only_reason: Some(MAIL.as_str()),
                request_id: request.request_id,
            },
            Some(ApprovedFile(&review.expected)),
        )?;
        // The new grant is still private to this call. Roll it back if a
        // transition won during file validation or publishing the decision failed.
        let finalized = (|| {
            if !current() {
                return Err(stale("mail-request-changed"));
            }
            let mut state = self.lifecycle();
            state.verify(request.target)?;
            if !state.mail.valid(&review.ticket) || state.mail.scope(disk.saved()) != review.scope {
                return Err(stale("mail-review-expired"));
            }
            self.scope
                .peek_grant(&receipt.grant_id, &request.target.label)?;
            if let Some(staged) = persist {
                staged.publish()?;
                state.mail.session = None;
            } else if choice == Allow::Session {
                state.mail.session = Some(disk.saved().clone());
            }
            state.mail.interrupt();
            Ok(())
        })();
        if let Err(error) = finalized {
            self.scope
                .active()?
                .grants
                .cancel_pending(&receipt.grant_id, &request.target.label);
            return Err(error);
        }
        Ok(receipt)
    }
}
