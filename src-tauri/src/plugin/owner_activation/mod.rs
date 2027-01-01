//! Owner-only signed renderer decisions. A separate exclusive desktop may
//! disable one unused signed renderer. Never installs or issues host commands.
mod deactivation;
pub(crate) use deactivation::Eligibility;
use deactivation::IdleRenderer;
mod evidence;
mod target;
#[cfg(test)]
mod tests;

use super::{
    PluginError, PluginRecord, PluginRegistry, current_platform, enabled::Transition,
    frontend::PackageTrust, install::ModuleInstaller, verify::InstalledTrust,
};
use evidence::Registration;
use std::{
    fs::File,
    io::Write,
    path::PathBuf,
    sync::{Arc, MutexGuard, Weak, atomic::Ordering},
    time::{Duration, Instant},
};
use taomni_plugin_services::{CoreOperationPermit, OperationKind};
pub(crate) use target::{PERMISSION, Target};
use tempfile::NamedTempFile;

type Result<T> = std::result::Result<T, PluginError>;

pub(crate) fn denied() -> PluginError {
    PluginError::HostUnavailable("owner activation".into())
}

struct Locked<'a> {
    _lifecycle: MutexGuard<'a, ()>,
    original: File,
    registration: Registration,
    directory: PathBuf,
}

// A renderer only receives the archive digest and the explicit state. A ticket
// also pins the original in-memory cache generation, pointer, preference and
// installed file objects. It cannot survive a scan, reinstall or enable cycle.
pub(crate) struct Proof {
    target: Target,
    enabled: bool,
    archive: String,
    layout: [u8; 32],
    preference: [u8; 32],
    tree: [u8; 32],
    cache: Weak<PackageTrust>,
}

impl Proof {
    pub(crate) fn target(&self) -> Target {
        self.target
    }
    pub(crate) fn enabled(&self) -> bool {
        self.enabled
    }
    pub(crate) fn archive(&self) -> &str {
        &self.archive
    }

    fn same_source(&self, other: &Self) -> bool {
        self.target == other.target
            && self.archive == other.archive
            && self.layout == other.layout
            && self.tree == other.tree
    }

    fn authorizes(&self, checked: &Self) -> bool {
        !self.enabled
            && !checked.enabled
            && self.same_source(checked)
            && self.preference == checked.preference
            && self.cache.ptr_eq(&checked.cache)
            && self.cache.upgrade().is_some()
    }

    pub(crate) fn observed_enabled(&self, fresh: &Self) -> bool {
        !self.enabled
            && fresh.enabled
            && self.same_source(fresh)
            && self.preference != fresh.preference
            && !self.cache.ptr_eq(&fresh.cache)
            && fresh.cache.upgrade().is_some()
    }

    #[cfg(test)]
    pub(crate) fn detached_verified(target: Target) -> Self {
        let mut proof = Self::detached(target);
        proof.enabled = true;
        proof
    }

    #[cfg(test)]
    pub(crate) fn detached(target: Target) -> Self {
        Self {
            target,
            enabled: false,
            archive: "a".repeat(64),
            layout: [1; 32],
            preference: [2; 32],
            tree: [3; 32],
            cache: Weak::new(),
        }
    }
}

struct Checked {
    record: PluginRecord,
    proof: Proof,
    trust: InstalledTrust,
}

/// Created under the lifecycle and cross-process mutation guards. The caller
/// supplies the final renderer and subscription guard; there is no generic
/// action, destination, permission or module parameter at the point of use.
pub(crate) struct Publication<'a> {
    transition: Transition<'a>,
    permit: &'a CoreOperationPermit,
    destination: PathBuf,
    staged: NamedTempFile,
    idle: Option<&'a IdleRenderer<'a>>,
}

impl Publication<'_> {
    pub(crate) fn commit(self) -> Result<PluginRecord> {
        self.permit
            .with_current(|| {
                // A document reader cannot pass enabled_record while the
                // transition owns the write gate. Recheck leases at rename.
                if let Some(guard) = &self.idle {
                    guard.ensure_current()?;
                }
                self.transition.publish(|| {
                    self.staged
                        .persist(&self.destination)
                        .map_err(|e| e.error)?;
                    Ok(())
                })
            })
            .map_err(|_| denied())?
    }
}

impl PluginRegistry {
    fn available(&self) -> Result<()> {
        if self.quiescence.load(Ordering::Acquire) != 0
            || self.shutting_down.load(Ordering::Acquire)
        {
            return Err(denied());
        }
        Ok(())
    }

    fn owner_module_locked(&self, target: Target) -> Result<Locked<'_>> {
        // Never wait for lifecycle drain behind a lease of our own.
        let lifecycle = self.lifecycle.try_lock().map_err(|_| denied())?;
        self.available()?;
        evidence::directory(self.root())?;
        let installer = ModuleInstaller::new(self.root());
        let original = installer.try_existing_mutations()?;
        let registration = evidence::registration(self, target, &original)?;
        let directory = installer.version_dir(target.slug(), target.version())?;
        Ok(Locked {
            _lifecycle: lifecycle,
            original,
            registration,
            directory,
        })
    }

    fn checked_activation(&self, target: Target, live: impl Fn() -> bool) -> Result<Checked> {
        self.available()?;
        if !live() {
            return Err(denied());
        }
        // Capture identity before the expensive archive verification. Neither
        // the app writer, registry lifecycle nor a Vault lease spans hashing.
        let (registration, directory) = {
            let current = self.owner_module_locked(target)?;
            (current.registration, current.directory)
        };
        let tree = evidence::tree(&directory)?;
        let record = self.get(target.slug()).ok_or_else(denied)?;
        if !target.matches(&record, registration.enabled) || !live() {
            return Err(denied());
        }
        let cache = self
            .frontend_trust
            .read()
            .map_err(|_| denied())?
            .get(&directory)
            .cloned()
            .ok_or_else(denied)?;
        let trust = InstalledTrust::verify(&directory, current_platform())?;
        if trust.manifest() != &record.manifest
            || !trust.contains_file(target::ENTRY)
            || !cache.matches_installed(&trust)
            || !live()
        {
            return Err(denied());
        }
        let proof = Proof {
            target,
            enabled: registration.enabled,
            archive: trust.archive_sha256().to_owned(),
            layout: registration.layout,
            preference: registration.preference,
            tree,
            cache: Arc::downgrade(&cache),
        };
        Ok(Checked {
            record,
            proof,
            trust,
        })
    }

    fn final_activation_check(&self, current: &Locked<'_>, checked: &Checked) -> Result<()> {
        let expected = &checked.proof;
        let target = expected.target;
        if expected.layout != current.registration.layout
            || expected.preference != current.registration.preference
            || expected.enabled != current.registration.enabled
            || self.get(target.slug()).as_ref() != Some(&checked.record)
            || !self
                .frontend_trust
                .read()
                .map_err(|_| denied())?
                .get(&current.directory)
                .is_some_and(|v| expected.cache.ptr_eq(&Arc::downgrade(v)))
            || expected.tree != evidence::tree(&current.directory)?
            || current.registration != evidence::registration(self, target, &current.original)?
        {
            return Err(denied());
        }
        self.available()
    }

    pub(crate) fn inspect_owner_activation(
        &self,
        target: Target,
        live: impl Fn() -> bool,
    ) -> Result<Proof> {
        let checked = self.checked_activation(target, &live)?;
        let permit = self
            .admit_core_operation(
                OperationKind::ReadData,
                Instant::now() + Duration::from_secs(5),
            )
            .map_err(|_| denied())?;
        let current = self.owner_module_locked(target)?;
        self.final_activation_check(&current, &checked)?;
        if !live() {
            return Err(denied());
        }
        permit.with_current(|| checked.proof).map_err(|_| denied())
    }

    pub(crate) fn enable_owner_activation(
        &self,
        original: &Proof,
        live: impl Fn() -> bool,
        recheck_document: impl FnOnce() -> bool,
        authorize: impl FnOnce(Publication<'_>) -> Result<PluginRecord>,
    ) -> Result<PluginRecord> {
        self.change_owner_state(original, true, live, recheck_document, authorize)
    }

    pub(crate) fn disable_owner_renderer(
        &self,
        original: &Proof,
        live: impl Fn() -> bool,
        recheck_document: impl FnOnce() -> bool,
        authorize: impl FnOnce(Publication<'_>) -> Result<PluginRecord>,
    ) -> Result<PluginRecord> {
        self.change_owner_state(original, false, live, recheck_document, authorize)
    }

    fn change_owner_state(
        &self,
        original: &Proof,
        enable: bool,
        live: impl Fn() -> bool,
        recheck_document: impl FnOnce() -> bool,
        authorize: impl FnOnce(Publication<'_>) -> Result<PluginRecord>,
    ) -> Result<PluginRecord> {
        if enable == original.enabled || !enable && !original.target.supports_disable() {
            return Err(denied());
        }
        let checked = self.checked_activation(original.target, &live)?;
        let matches = if enable {
            original.authorizes(&checked.proof)
        } else {
            original.authorizes_disable(&checked.proof)
        };
        if !matches || !recheck_document() || !live() {
            return Err(denied());
        }
        let permit = self
            .admit_core_operation(
                OperationKind::WriteData,
                Instant::now() + Duration::from_secs(5),
            )
            .map_err(|_| denied())?;
        let current = self.owner_module_locked(original.target)?;
        if current.registration.enabled != original.enabled
            || current.registration.preference != original.preference
        {
            return Err(denied());
        }
        // Keep the data lease through persistence and read-back. A hostless
        // idle module has nothing to stop. Invoking stop_host here would
        // incorrectly delete stale transfer files as a side effect.
        let idle = if enable {
            None
        } else {
            Some(IdleRenderer::claim(self, original.target)?)
        };
        let next = if enable {
            current.registration.next.clone()
        } else {
            evidence::disabled(&current.registration.next, original.target)?
        };
        // Only an unpredictable, private, same-directory file is prepared.
        // Never follow state.json.tmp or replay another caller's pending file.
        let mut staged = NamedTempFile::new_in(self.root())?;
        staged.write_all(&next)?;
        staged.as_file_mut().sync_all()?;
        self.final_activation_check(&current, &checked)?;
        if !live() {
            return Err(denied());
        }
        evidence::matches_stage(&staged, &next)?;
        let publication = Publication {
            transition: self.enabled_transition(
                &checked.record,
                enable,
                enable.then_some((current.directory.clone(), checked.trust)),
            )?,
            permit: &permit,
            destination: self.state_path(),
            staged,
            idle: idle.as_ref(),
        };
        let record = authorize(publication)?;
        if let Some(guard) = &idle {
            guard.ensure_current()?;
        }
        if !original.target.matches(&record, enable) {
            return Err(denied());
        }
        let persisted = evidence::registration(self, original.target, &current.original)?;
        if persisted.enabled != enable
            || persisted.next != current.registration.next
            || persisted.layout != original.layout
            || persisted.preference == original.preference
        {
            return Err(denied());
        }
        Ok(record)
    }
}
