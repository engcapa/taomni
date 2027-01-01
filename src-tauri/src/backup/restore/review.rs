//! Confirm an Agent archive against the exact verified manifest that the
//! main desktop inspected. A token is never part of a saved manifest,
//! backup, restore intent or journal. Vault password verification is separate.
use super::{BackupManifest, StageRestoreResult, agent};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager, WebviewWindow};

#[path = "previous.rs"]
pub(in crate::backup) mod previous;

type Result<T> = std::result::Result<T, String>;
const EXPIRED: &str = "AGENT_RESTORE_REVIEW_CHANGED";
const DENIED: &str = "AGENT_RESTORE_MAIN_REQUIRED";
const TTL: Duration = Duration::from_secs(300);

#[derive(Clone, PartialEq, Eq)]
pub(in crate::backup) struct Origin {
    main: bool,
    writable: bool,
    unlocked: bool,
    instance: String,
    generation: String,
    pub(in crate::backup) vault_epoch: u64,
}

impl Origin {
    pub(in crate::backup) fn capture(app: &AppHandle, window: &WebviewWindow) -> Self {
        let state = app.state::<crate::state::AppState>();
        let service = state.core.orchestration.service();
        Self {
            main: window.label() == "main" && app.get_webview_window("main").is_some(),
            writable: service.is_primary_writer() && !service.is_read_only(),
            unlocked: !service.is_vault_locked(),
            instance: service.instance_id().to_owned(),
            generation: service.generation().to_owned(),
            vault_epoch: service.vault_epoch(),
        }
    }

    fn require(&self, fresh: &Self) -> Result<()> {
        if !self.main
            || !self.writable
            || !self.unlocked
            || self.instance.is_empty()
            || self.generation.is_empty()
        {
            return Err(DENIED.into());
        }
        if self != fresh {
            return Err(EXPIRED.into());
        }
        Ok(())
    }
}

struct Ticket {
    token: String,
    owner: Origin,
    profile: PathBuf,
    path: PathBuf,
    manifest: [u8; 32],
    expires: Instant,
    recovery: Option<super::resume::Recovery>,
}

// The original wire manifest remains flat for existing clients. The
// optional field is issued only for archives containing the Agent member.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Inspection {
    review_id: String,
    #[serde(flatten)]
    manifest: BackupManifest,
    #[serde(skip_serializing_if = "Option::is_none")]
    agent_restore_review: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    agent_staging_recovery: Option<super::resume::Offer>,
}

fn fingerprint(manifest: &BackupManifest) -> Result<[u8; 32]> {
    let mut hash = Sha256::new();
    hash.update(b"taomni.agent.restore.manifest.v1\0");
    hash.update(serde_json::to_vec(manifest).map_err(|_| EXPIRED)?);
    Ok(hash.finalize().into())
}

#[derive(Default)]
pub(in crate::backup) struct Reviews(Mutex<Option<Ticket>>);

impl Reviews {
    pub(in crate::backup) fn invalidate(&self, owner: &Origin) -> Result<()> {
        if owner.main {
            self.0.lock().map_err(|_| EXPIRED)?.take();
        }
        Ok(())
    }

    // A late dismissal may release only its own transient review. It
    // cannot cancel a replacement selection and does not reopen an archive.
    pub(in crate::backup) fn withdraw(
        &self,
        owner: &Origin,
        path: &Path,
        token: &str,
    ) -> Result<()> {
        if !owner.main
            || token.len() != 32
            || !token
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            return Err(DENIED.into());
        }
        let mut pending = self.0.lock().map_err(|_| EXPIRED)?;
        if pending.as_ref().is_some_and(|entry| {
            entry.owner.instance == owner.instance
                && entry.owner.generation == owner.generation
                && entry.token == token
                && entry.path == path
        }) {
            pending.take();
        }
        Ok(())
    }

    fn issue(
        &self,
        profile: &Path,
        path: &Path,
        owner: &Origin,
        fresh: &Origin,
        manifest: BackupManifest,
    ) -> Result<Inspection> {
        let review_id = super::archive_review::fingerprint(&manifest)?;
        if !agent::included(&manifest) {
            return Ok(Inspection {
                review_id,
                manifest,
                agent_restore_review: None,
                agent_staging_recovery: None,
            });
        }
        owner.require(fresh)?;
        let recovery = super::resume::discover(profile, &manifest)?;
        let offer = recovery.as_ref().map(|r| r.offer.clone());
        agent::check_safety_copy(profile)?;
        let token = uuid::Uuid::new_v4().simple().to_string();
        let ticket = Ticket {
            token: token.clone(),
            profile: profile.to_owned(),
            path: path.to_owned(),
            owner: owner.clone(),
            manifest: fingerprint(&manifest)?,
            expires: Instant::now() + TTL,
            recovery,
        };
        *self.0.lock().map_err(|_| EXPIRED)? = Some(ticket);
        Ok(Inspection {
            review_id,
            manifest,
            agent_restore_review: Some(token),
            agent_staging_recovery: offer,
        })
    }

    pub(in crate::backup) fn inspect(
        &self,
        profile: &Path,
        path: &Path,
        password: Option<&str>,
        owner: &Origin,
        current: impl Fn() -> Origin,
    ) -> Result<Inspection> {
        self.invalidate(owner)?;
        let manifest = super::inspect_archive(path, password)?;
        let report = self.issue(profile, path, owner, &current(), manifest)?;
        if let Some(token) = &report.agent_restore_review {
            if let Err(error) = owner.require(&current()) {
                self.withdraw(owner, path, token)?;
                return Err(error);
            }
        }
        Ok(report)
    }

    fn take(
        &self,
        profile: &Path,
        path: &Path,
        owner: &Origin,
        fresh: &Origin,
        review: Option<&str>,
    ) -> Result<Option<Ticket>> {
        let Some(review) = review else {
            return Ok(None);
        };
        owner.require(fresh)?;
        let mut entry = self.0.lock().map_err(|_| EXPIRED)?;
        if entry.as_ref().is_none_or(|e| e.token != review) {
            return Err(EXPIRED.into());
        }
        let ticket = entry.take().ok_or(EXPIRED)?;
        if ticket.owner != *owner
            || ticket.profile != profile
            || ticket.path != path
            || Instant::now() >= ticket.expires
        {
            return Err(EXPIRED.into());
        }
        Ok(Some(ticket))
    }

    // A legacy stage call is unable to adopt any unpaired directory.
    // An explicit recovery decision binds the separate runtime-only ID.
    pub(in crate::backup) fn resume<G>(
        &self,
        profile: &Path,
        path: &Path,
        password: Option<&str>,
        review_id: Option<&str>,
        confirmation: (&str, &str),
        owner: &Origin,
        current: impl Fn() -> Origin,
        permit: impl Fn() -> Result<G>,
    ) -> Result<StageRestoreResult> {
        let (token, consent) = confirmation;
        let fresh = current();
        if owner.require(&fresh).is_err() {
            // Only the superseded owner may discard this particular
            // recovery decision. A different review remains untouched.
            self.withdraw(owner, path, token)?;
            return Err(EXPIRED.into());
        }
        let ticket = self
            .take(profile, path, owner, &fresh, Some(token))?
            .ok_or(EXPIRED)?;
        let recovery = ticket.recovery.as_ref().ok_or(EXPIRED)?;
        if consent != recovery.offer.id {
            return Err(EXPIRED.into());
        }
        let (manifest, archive) = super::verified_archive(path, password).map_err(|_| EXPIRED)?;
        validate_manifest(Some(&ticket), &manifest)?;
        super::archive_review::require_match(&manifest, review_id)?;
        drop(archive);
        recovery.publish(profile, manifest, consent, || {
            owner.require(&current())?;
            let gate = permit()?;
            if Instant::now() >= ticket.expires {
                return Err(EXPIRED.into());
            }
            Ok(gate)
        })
    }

    // The stage command verifies the current Vault master password before
    // entering this method. It never queues a CLI or changes permissions.
    pub(in crate::backup) fn stage<G>(
        &self,
        profile: &Path,
        path: &Path,
        password: Option<&str>,
        review_id: Option<&str>,
        review: Option<&str>,
        owner: &Origin,
        current: impl Fn() -> Origin,
        permit: impl Fn() -> Result<G>,
    ) -> Result<StageRestoreResult> {
        let ticket = self.take(profile, path, owner, &current(), review)?;
        if ticket.as_ref().is_some_and(|t| t.recovery.is_some()) {
            return Err(EXPIRED.into());
        }
        let (manifest, archive) = super::verified_archive(path, password).map_err(|e| {
            if ticket.is_some() {
                EXPIRED.to_owned()
            } else {
                e
            }
        })?;
        validate_manifest(ticket.as_ref(), &manifest)?;
        super::archive_review::require_match(&manifest, review_id)?;
        super::stage_verified(profile, manifest, archive, || {
            owner.require(&current())?;
            let gate = permit()?;
            if ticket
                .as_ref()
                .is_none_or(|item| Instant::now() >= item.expires)
            {
                return Err(EXPIRED.into());
            }
            Ok(gate)
        })
    }
}

fn validate_manifest(ticket: Option<&Ticket>, manifest: &BackupManifest) -> Result<()> {
    match (ticket, agent::included(manifest)) {
        (None, false) => Ok(()),
        (Some(ticket), true) if ticket.manifest == fingerprint(manifest)? => Ok(()),
        _ => Err(EXPIRED.into()),
    }
}

// Prepare the potentially large JSON before entering the Vault gate. Only
// publish both fixed names once the current owner has been rechecked. Never
// overwrite another operation's recovery material after a delayed decision.
pub(super) fn publish<G>(
    profile: &Path,
    temp: tempfile::TempDir,
    intent: &super::RestoreIntent,
    permit: impl FnOnce() -> Result<G>,
) -> Result<()> {
    use crate::filebrowser::local_ops::rename_no_replace;
    const PENDING: &str = "AGENT_RESTORE_ALREADY_PENDING";
    let mut prepared = tempfile::NamedTempFile::new_in(profile).map_err(|e| e.to_string())?;
    serde_json::to_writer_pretty(&mut prepared, intent).map_err(|e| e.to_string())?;
    prepared.as_file().sync_all().map_err(|e| e.to_string())?;
    if agent::included(&intent.manifest) {
        agent::check_safety_copy(profile)?;
    }
    let pending = profile.join(super::PENDING_RESTORE_DIR);
    let output = profile.join(super::RESTORE_INTENT_FILE);
    let journal = profile.join(super::JOURNAL_FILE);
    let _gate = permit()?;
    for path in [&pending, &output, &journal] {
        if !matches!(path.symlink_metadata(),Err(e) if e.kind()==std::io::ErrorKind::NotFound) {
            return Err(PENDING.into());
        }
    }
    rename_no_replace(temp.path(), &pending).map_err(|_| PENDING)?;
    // Do not reclaim a directory by pathname after publication. An
    // interleaved restore may already own that name. A missing intent
    // keeps the staged files intact for reviewed recovery.
    let _ = temp.keep();
    prepared.persist_noclobber(output).map_err(|_| PENDING)?;
    Ok(())
}

#[cfg(test)]
#[path = "review_tests.rs"]
mod tests;
