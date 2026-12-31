//! Explicit, read-only measurement of the already selected sibling.
//! No path, expected digest or package data comes from the renderer.
use super::{CliReview, OrchestrationError, conflict, platform::Identity, unavailable};
#[cfg(target_os = "linux")]
use crate::orchestration::model_gateway::fingerprint_matching;
use serde::Serialize;
use std::{path::Path, sync::Mutex};

type Result<T> = std::result::Result<T, OrchestrationError>;

#[derive(Serialize)]
pub(super) struct Artifact {
    sha256: String,
    bytes: u64,
}

pub(super) fn measure<G>(
    before: CliReview,
    authority: impl Fn() -> Result<G>,
    snapshot: impl FnOnce() -> CliReview,
) -> Result<CliReview> {
    // A second request must not queue another large read after the first
    // finishes, even when its renderer has already left the settings page.
    static READING: Mutex<()> = Mutex::new(());
    let _reader = READING.try_lock().map_err(|_| conflict())?;
    #[cfg(any(windows, target_os = "macos"))]
    return check(before, authority, snapshot, super::desktop::read);
    #[cfg(target_os = "linux")]
    check(before, authority, snapshot, |path, id, current| {
        fingerprint_matching(path, current, |file| id.matches_file(file))
            .map(|(digest, file)| (digest, file.len()))
            .map_err(|_| unavailable())
    })
}

pub(super) fn check<G>(
    before: CliReview,
    authority: impl Fn() -> Result<G>,
    snapshot: impl FnOnce() -> CliReview,
    read: impl FnOnce(&Path, &Identity, &dyn Fn() -> Result<()>) -> Result<(String, u64)>,
) -> Result<CliReview> {
    let target = before.path.as_deref().ok_or_else(unavailable)?;
    let id = before.identity.as_ref().ok_or_else(unavailable)?;
    if before.execution_issue.is_some() || before.artifact.is_some() {
        return Err(conflict());
    }
    let current = || authority().map(drop);
    current()?;
    let (sha256, bytes) = read(target, id, &current)?;
    let _release = authority()?;
    let mut after = snapshot();
    if before.revision != after.revision
        || before.path != after.path
        || before.shim != after.shim
        || before.state != after.state
        || before.identity != after.identity
        || after.execution_issue.is_some()
        || bytes != id.size()
        || sha256.len() != 64
        || !sha256
            .bytes()
            .all(|v| v.is_ascii_hexdigit() && !v.is_ascii_uppercase())
    {
        return Err(conflict());
    }
    after.artifact = Some(Artifact { sha256, bytes });
    Ok(after)
}
