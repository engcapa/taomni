//! Validate the journal's original mapping before opening a saved path.
//! Numbered positions are the producer's journal order, not the order of
//! the live files, and include holes and every non-Agent destination.
use super::super::paths::{checked_path, valid_mail_attachment_path, valid_mail_object_path};
use super::{RestoreJournal, RollbackEntry, no_symlink_ancestors};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};

pub(super) const INVALID: &str = concat!(
    "Invalid restore safety-copy inventory. Preserve the original journal and backups. ",
    "Do not rename, renumber or fill missing positions."
);

#[derive(PartialEq, Eq, Debug)]
pub(super) enum Layout {
    Numbered(PathBuf),
    Legacy,
}

fn relative(root: &Path, path: &Path) -> Option<String> {
    let raw = path.strip_prefix(root).ok()?.to_str()?;
    #[cfg(windows)]
    let value = raw.replace('\\', "/");
    #[cfg(not(windows))]
    let value = raw.to_owned();
    checked_path(&value).ok()?;
    Some(value)
}

fn sqlite(name: &str) -> &str {
    ["-journal", "-shm", "-wal"]
        .into_iter()
        .find_map(|suffix| name.strip_suffix(suffix))
        .unwrap_or(name)
}

fn target(root: &Path, path: &Path, owners: &[String]) -> bool {
    // These four destinations are the only existing archive mappings
    // outside the data root. They remain under the local settings root.
    if path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            matches!(name, "ai.json" | "proxy.json" | "mirror.json" | "sdk.json")
                && crate::resolved_config_dir()
                    .is_some_and(|base| path == base.join("taomni").join(name))
        })
    {
        return true;
    }
    let Some(value) = relative(root, path) else {
        return false;
    };
    match sqlite(&value) {
        "taomni.db"
        | "notes.db"
        | "orchestration.db"
        | "vault.db"
        | "mfa.db"
        | "local-history/history.db" => return true,
        _ => {}
    }
    if matches!(
        value.as_str(),
        "tunnels.json" | "ssh-server/host_ed25519" | "rdp-server/cert.pem" | "rdp-server/key.pem"
    ) {
        return true;
    }
    let pieces = value.split('/').collect::<Vec<_>>();
    match pieces.as_slice() {
        ["plugins", ".retained-data", name] => owners
            .iter()
            .any(|owner| name.strip_suffix(".json") == Some(owner.as_str())),
        ["plugins", owner, "data", _, ..] => owners.iter().any(|slug| slug.as_str() == *owner),
        ["mail-cache", name] => {
            sqlite(name).ends_with(".db")
                || name.ends_with(".generation")
                || name.ends_with(".redirect.json")
        }
        ["mail-cache", ..] => valid_mail_object_path(&value) || valid_mail_attachment_path(&value),
        _ => false,
    }
}

fn original_directory(root: &Path, entry: &RollbackEntry) -> Result<Option<PathBuf>, String> {
    let Some(path) = relative(root, &entry.saved) else {
        return Err(INVALID.into());
    };
    let mut components = path.split('/');
    if components.next() != Some("backups") {
        return Ok(None);
    }
    let Some(dir) = components.next() else {
        return Err(INVALID.into());
    };
    let Some(key) = dir.strip_prefix("restore-") else {
        return Ok(None);
    };
    let id = uuid::Uuid::parse_str(key).map_err(|_| INVALID)?;
    if id.get_version_num() != 4
        || id.get_variant() != uuid::Variant::RFC4122
        || id.to_string() != key
    {
        return Err(INVALID.into());
    }
    Ok(Some(root.join("backups").join(dir)))
}

fn old_saved(root: &Path, path: &Path) -> bool {
    // Legacy rollback.db and the original unnumbered backup names. A
    // placeholder for an absent destination is never opened or trusted.
    let Some(relative) = relative(root, path) else {
        return false;
    };
    let components = relative.split('/').collect::<Vec<_>>();
    matches!(
        components.as_slice(),
        ["rollback.db"] | ["backups", _] | ["backups", "pre_restore_safety_copy", _]
    )
}

fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

// A Windows pathname can address the same destination with different
// casing. Even two individually valid entries may not bind one file.
fn key(path: &Path) -> std::borrow::Cow<'_, Path> {
    #[cfg(windows)]
    return std::borrow::Cow::Owned(PathBuf::from(path.to_string_lossy().to_lowercase()));
    #[cfg(not(windows))]
    std::borrow::Cow::Borrowed(path)
}

impl Layout {
    pub(super) fn validate(root: &Path, journal: &RestoreJournal) -> Result<Self, String> {
        if journal.committed || journal.entries.is_empty() {
            return Err(INVALID.into());
        }
        let mut folder = journal
            .agent_copies
            .as_ref()
            .map(|r| r.safety(root))
            .transpose()?;
        let mut targets = HashSet::new();
        let mut sources = HashSet::new();
        let mut with_digest = false;
        let mut without_digest = false;
        for row in &journal.entries {
            if !target(root, &row.path, &journal.plugin_owners)
                || !targets.insert(key(&row.path))
                || row
                    .saved_sha256
                    .as_ref()
                    .is_some_and(|v| !row.existed || !digest(v))
            {
                return Err(INVALID.into());
            }
            if row.existed {
                if !sources.insert(key(&row.saved)) {
                    return Err(INVALID.into());
                }
                with_digest |= row.saved_sha256.is_some();
                without_digest |= row.saved_sha256.is_none();
            }
            if let Some(parent) = original_directory(root, row)? {
                if folder.as_ref().is_some_and(|expected| *expected != parent) {
                    return Err(INVALID.into());
                }
                folder = Some(parent);
            }
        }
        if !targets.is_disjoint(&sources) || with_digest && without_digest {
            return Err(INVALID.into());
        }
        if journal.agent_copies.is_some()
            && super::MEMBERS
                .iter()
                .any(|name| !targets.contains::<Path>(key(&root.join(name)).as_ref()))
        {
            return Err(INVALID.into());
        }
        if let Some(parent) = folder {
            if without_digest
                || journal.entries.iter().enumerate().any(|(number, row)| {
                    row.saved.as_os_str() != parent.join(number.to_string()).as_os_str()
                })
            {
                return Err(INVALID.into());
            }
            Ok(Self::Numbered(parent))
        } else if journal
            .entries
            .iter()
            .all(|row| !row.existed || old_saved(root, &row.saved))
        {
            Ok(Self::Legacy)
        } else {
            Err(INVALID.into())
        }
    }

    pub(super) fn verify_positions(&self, entries: &[RollbackEntry]) -> Result<(), String> {
        let Self::Numbered(folder) = self else {
            return Ok(());
        };
        no_symlink_ancestors(folder).map_err(|_| INVALID)?;
        let mut remaining = entries.iter().filter(|r| r.existed).count();
        // Never open an unrecorded path from an enumeration. Resolve every
        // name to an exact position before checking the recorded files.
        for item in fs::read_dir(folder).map_err(|_| INVALID)? {
            let name = item.map_err(|_| INVALID)?.file_name();
            let name = name.to_str().ok_or(INVALID)?;
            let n = name.parse::<usize>().map_err(|_| INVALID)?;
            if n.to_string() != name || !entries.get(n).is_some_and(|row| row.existed) {
                return Err(INVALID.into());
            }
            remaining = remaining.checked_sub(1).ok_or(INVALID)?;
        }
        if remaining != 0 {
            return Err(INVALID.into());
        }
        Ok(())
    }
}
