//! A directory check is read-only and never enumerates transcript contents.
//! Bind the native object, profile and owner seen just before explicit submit.
use super::*;
pub(crate) const REVIEW: &str = "orchestration_usage_import_directory";

fn local_path(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        matches!(path.components().next(), Some(Component::Prefix(p))
            if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    }
    #[cfg(not(windows))]
    true
}

pub(super) fn open(raw: &str) -> Result<Directory> {
    let path = Path::new(raw);
    if raw.is_empty() || raw.len() > 8192 || raw.chars().any(char::is_control) || !local_path(path)
    {
        return Err(invalid());
    }
    let root = Directory::new(path)?;
    if !local_path(&root.path) || root.path.to_str().is_none() {
        return Err(invalid());
    }
    Ok(root)
}

pub(super) fn review(
    owner: &OrchestrationService,
    actor: &AuthenticatedPrincipal,
    epoch: u64,
    root: &Directory,
) -> String {
    let material = json!([
        "usage.directory.v1",
        key(actor),
        owner.generation(),
        owner.instance_id(),
        epoch,
        root.path,
        root.identity
    ]);
    hex::encode(Sha256::digest(material.to_string()))
}

pub(crate) fn check(
    owner: &OrchestrationService,
    actor: &AuthenticatedPrincipal,
    generation: &str,
    epoch: u64,
    directory: &str,
    request_id: &str,
) -> Result<Value> {
    usage_scan_jobs::verify_owner(actor)?;
    if generation != owner.generation()
        || !owner.is_primary_writer()
        || !Uuid::parse_str(request_id)
            .is_ok_and(|id| id.get_version_num() == 4 && id.to_string() == request_id)
    {
        return Err(stale());
    }
    drop(owner.authority_guard(REVIEW, epoch)?);
    let root = open(directory)?;
    // A readable directory is required. Do not list children on every edit.
    drop(std::fs::read_dir(&root.path).map_err(|_| invalid())?);
    root.check()?;
    let _gate = owner.authority_guard(REVIEW, epoch)?;
    Ok(json!({
        "generation":generation,
        "windowLabel":actor.channel.strip_prefix("desktop:").ok_or_else(invalid)?,
        "requestId":request_id,
        "review":review(owner,actor,epoch,&root)
    }))
}
