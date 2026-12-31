//! Reauthenticate the original signed credential documents outside the
//! store and Vault writer guards. Only the current selected seed is opened.
//! Neither raw documents nor credential material live on an approval.
use super::{Chain, Record, Result, hash, invalid};
#[cfg(test)]
use super::{History, Span};
use crate::orchestration::{
    billing_identity::retired_window,
    provider_accounts::valid_slot,
    provider_home::login_identity,
    provider_private::{private_directory, private_file},
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

#[derive(Clone)]
pub(in crate::orchestration) struct Guard {
    root: PathBuf,
    provider: String,
    slots: Vec<Option<String>>,
    until: i64,
    live: String,
    stamp: [u8; 32],
}

fn append(h: &mut Sha256, path: &Path, directory: bool) -> Result<()> {
    if directory {
        private_directory(path)?;
    } else {
        private_file(path)?;
    }
    let meta = path.symlink_metadata().map_err(|_| invalid())?;
    if directory != meta.is_dir() || !directory && (!meta.is_file() || meta.nlink() != 1) {
        return Err(invalid());
    }
    h.update(
        json!([
            meta.dev(),
            meta.ino(),
            meta.uid(),
            meta.mode(),
            meta.len(),
            meta.mtime(),
            meta.mtime_nsec(),
            meta.ctime(),
            meta.ctime_nsec()
        ])
        .to_string(),
    );
    Ok(())
}

impl Guard {
    fn directory(&self, slot: Option<&str>) -> PathBuf {
        let base = self.root.join("provider-login").join(&self.provider);
        slot.map_or_else(|| base.clone(), |name| base.join("accounts").join(name))
    }

    fn version(&self) -> Result<[u8; 32]> {
        let mut h = Sha256::new();
        h.update(b"taomni.provider.retained-documents.v1\0");
        let base = self.directory(None);
        for dir in [
            self.root.join("provider-login"),
            base.clone(),
            base.join("accounts"),
        ] {
            append(&mut h, &dir, true)?;
        }
        for (index, slot) in self.slots.iter().enumerate() {
            if slot.as_deref().is_some_and(|s| !valid_slot(s)) {
                return Err(invalid());
            }
            let dir = self.directory(slot.as_deref());
            if slot.is_some() {
                append(&mut h, &dir, true)?;
            }
            append(&mut h, &dir.join("credential.proof.json"), false)?;
            if index + 1 == self.slots.len() {
                append(&mut h, &dir.join("credential.json"), false)?;
            }
        }
        Ok(h.finalize().into())
    }

    pub(in crate::orchestration) fn current(&self, profile: &Path, now: i64) -> bool {
        self.root == profile && now < self.until && self.version().is_ok_and(|v| v == self.stamp)
    }

    pub(in crate::orchestration) fn refresh(&self, profile: &Path, now: i64) -> Result<()> {
        if !self.current(profile, now) {
            return Err(invalid());
        }
        let slot = self
            .slots
            .last()
            .and_then(Option::as_deref)
            .ok_or_else(invalid)?;
        let signed =
            login_identity(profile, &self.provider, Some(slot), now)?.ok_or_else(invalid)?;
        if signed.expires != self.until
            || hash(&json!(signed.login)) != self.live
            || !self.current(profile, now)
        {
            return Err(invalid());
        }
        Ok(())
    }

    pub(in crate::orchestration) fn proof(&self) -> [u8; 32] {
        self.stamp
    }
}

// Legacy and immediately active schedules require the credential to
// have been usable at approval. A separately proven future window must
// instead begin at the exact signed expiry of the preceding login.
fn window_matches(chain: &Chain, index: usize, start: i64) -> bool {
    let Some(period) = chain.periods.get(index) else {
        return false;
    };
    match (period.scheduled, period.activated, period.window_start) {
        (None, None, None) => index == 0,
        (Some(when), Some(active), None) => index > 0 && start <= when && when < active,
        (Some(when), Some(active), Some(approved)) => {
            index > 0
                && start == approved
                && when < start
                && start == chain.periods[index - 1].expires
                && start <= active
                && active < period.expires
        }
        _ => false,
    }
}

#[cfg(test)]
pub(in crate::orchestration) fn verify_files(
    profile: &Path,
    spans: &[Span<'_>],
    chain: &Chain,
    now: i64,
    reset: i64,
    check: impl Fn() -> Result<()>,
) -> Result<Guard> {
    History::paid(spans).verify_files(profile, chain, now, reset, check)
}

pub(super) fn verify_records(
    profile: &Path,
    spans: &[Record],
    chain: &Chain,
    now: i64,
    reset: i64,
    check: impl Fn() -> Result<()>,
) -> Result<Guard> {
    check()?;
    let latest = &spans.last().ok_or_else(invalid)?.login;
    let until = chain.periods.last().ok_or_else(invalid)?.expires;
    if spans.len() != chain.periods.len() || !(now..=until).contains(&reset) {
        return Err(invalid());
    }
    let mut guard = Guard {
        root: profile.to_owned(),
        provider: latest.identity.provider.clone(),
        slots: spans.iter().map(|p| p.login.slot.clone()).collect(),
        live: hash(&json!(latest)),
        until,
        stamp: [0; 32],
    };
    guard.stamp = guard.version()?;
    for (index, (span, period)) in spans.iter().zip(&chain.periods).enumerate() {
        check()?;
        let e = &span.login;
        let dir = guard.directory(e.slot.as_deref());
        let (start, end) = retired_window(&dir.join("credential.json"), &e.identity, &e.witness)?;
        // Check the original approval mode, actual use and observations
        // against each retained signed document. No active seed is inferred.
        if span
            .usage
            .as_ref()
            .is_some_and(|used| start > used.first || used.last >= end)
            || (span.usage.is_none()
                && (period.approval.is_none() || period.window_start != Some(start) || end > now))
            || period.expires != end
            || !window_matches(chain, index, start)
            || chain
                .periods
                .get(index + 1)
                .and_then(|p| p.scheduled)
                .is_some_and(|t| start > t)
        {
            return Err(invalid());
        }
    }
    check()?;
    guard.refresh(profile, now)?;
    check()?;
    Ok(guard)
}
