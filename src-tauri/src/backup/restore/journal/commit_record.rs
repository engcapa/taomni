//! Record only the hash of the bytes produced by the authorized commit.
//! Cleanup, recovery, CLI inspection and failed restores cannot issue it.
use super::super::RestoreIntent;
use super::{MEMBERS, RestoreJournal};
use sha2::{Digest, Sha256};
use std::path::Path;

fn hexadecimal(raw: &str) -> bool {
    raw.len() == 64
        && raw
            .bytes()
            .all(|v| v.is_ascii_hexdigit() && !v.is_ascii_uppercase())
}

struct Record {
    name: String,
    value: String,
}

fn record(root: &Path, intent: &RestoreIntent, journal: &RestoreJournal) -> Option<Record> {
    let rotation = journal.agent_copies.as_ref()?;
    let key = rotation.directory.strip_prefix("restore-")?;
    let id = uuid::Uuid::parse_str(key).ok()?;
    if id.get_version_num() != 4
        || id.get_variant() != uuid::Variant::RFC4122
        || id.to_string() != key
        || !journal.committed
        || journal.profile_generation.is_none()
        || !journal.plugin_owners.is_empty()
        || intent.resumed_staging.is_some()
        || !intent.manifest.plugin_datasets.is_empty()
        || intent.manifest.app_name != "Taomni"
        || intent.manifest.format_version != 1
        || intent.manifest.created_at <= 0
        || intent.staged_at < intent.manifest.created_at
        || !matches!(
            intent.manifest.backup_scope.as_str(),
            "custom" | "core" | "full"
        )
        || !(1..=3).contains(&intent.manifest.files.len())
        || journal.entries.len() != 4 * intent.manifest.files.len()
        || rotation.previous.iter().flatten().any(|v| !hexadecimal(v))
        || rotation.previous[0].is_none() && rotation.previous.iter().any(Option::is_some)
    {
        return None;
    }
    let names = [MEMBERS[0], "taomni.db", "notes.db"];
    let mut roles = std::collections::BTreeSet::new();
    for primary in names.iter().take(intent.manifest.files.len()) {
        let expected = format!("databases/{primary}");
        if !intent
            .manifest
            .files
            .iter()
            .any(|v| v.path == expected && v.size_bytes > 0 && hexadecimal(&v.sha256))
        {
            return None;
        }
        for suffix in ["", "-wal", "-shm", "-journal"] {
            roles.insert(format!("{primary}{suffix}"));
        }
    }
    let safety = root.join("backups").join(&rotation.directory);
    for (n, (entry, role)) in journal.entries.iter().zip(roles).enumerate() {
        if entry.path.as_os_str() != root.join(&role).as_os_str()
            || entry.saved.as_os_str() != safety.join(n.to_string()).as_os_str()
            || entry.existed != entry.saved_sha256.is_some()
            || entry.saved_sha256.as_ref().is_some_and(|v| !hexadecimal(v))
            || role.ends_with(".db") && !entry.existed
        {
            return None;
        }
    }
    // The production control writer uses this exact serializer. Do not
    // re-open a surviving journal as a substitute for the committing caller.
    let raw = zeroize::Zeroizing::new(serde_json::to_vec_pretty(journal).ok()?);
    if raw.len() > 65536 {
        return None;
    }
    Some(Record {
        name: format!("agent-commit-{key}.sha256"),
        value: format!("{}\n", hex::encode(Sha256::digest(raw.as_slice()))),
    })
}

// No retry, directory creation, fallback to ordinary file IO or return
// value that could change an already committed restore decision.
fn save(record: Option<Record>, persist: impl FnOnce(&Record) -> bool) {
    if let Some(record) = record
        && !persist(&record)
    {
        tracing::warn!(target:"backup","Optional private Agent commit record unavailable. Restore cleanup continues.");
    }
}

#[cfg(windows)]
pub(super) fn preserve(root: &Path, intent: &RestoreIntent, journal: &RestoreJournal) -> bool {
    use taomni_profile_locks::windows_private_files::write_private_atomic;
    let backups = root.join("backups");
    let mut saved = false;
    save(record(root, intent, journal), |record| {
        let Ok(folder) = super::Directory::open(&backups) else {
            return false;
        };
        let path = backups.join(&record.name);
        saved = matches!(folder.member(&path), Ok(false))
            && write_private_atomic(&path, record.value.as_bytes(), false).is_ok()
            && matches!(folder.member(&path), Ok(true));
        saved
    });
    saved
}

#[cfg(test)]
mod tests {
    use super::super::{RollbackEntry, Rotation};
    use super::*;
    use crate::backup::{manifest::BackupManifest, restore::paths::destination};
    const KEY: &str = "1aa8a656-42f7-4cd1-bfff-175efe93ad05";
    const EPOCH: &str = "471912d7-8353-46c7-b9ea-99462858b94d";
    fn fixture(root: &Path) -> (RestoreIntent, RestoreJournal) {
        let directory = format!("restore-{KEY}");
        let mut manifest = BackupManifest::new("unit".into(), "custom".into(), false);
        let mut entries = vec![];
        for primary in [MEMBERS[0], "taomni.db"] {
            manifest.add_file(format!("databases/{primary}"), "a".repeat(64), 700);
            for suffix in ["", "-journal", "-shm", "-wal"] {
                entries.push(RollbackEntry {
                    path: root.join(format!("{primary}{suffix}")),
                    saved: root
                        .join("backups")
                        .join(&directory)
                        .join(entries.len().to_string()),
                    existed: suffix.is_empty(),
                    saved_sha256: suffix.is_empty().then(|| "b".repeat(64)),
                });
            }
        }
        let intent = RestoreIntent {
            staged_at: manifest.created_at,
            manifest,
            resumed_staging: None,
        };
        let journal = RestoreJournal {
            staged_objects_v1: None,
            committed: true,
            entries,
            plugin_owners: vec![],
            profile_generation: Some(
                taomni_plugin_api::services::ProfileGeneration::parse(EPOCH.to_owned()).unwrap(),
            ),
            agent_copies: Some(Rotation {
                directory,
                previous: Default::default(),
            }),
        };
        (intent, journal)
    }

    #[test]
    fn r711_commit_record_is_only_a_digest_of_the_authorized_bytes_and_is_not_an_archive_target() {
        let root = Path::new("owner");
        let (intent, journal) = fixture(root);
        let issued = record(root, &intent, &journal).unwrap();
        let raw = serde_json::to_vec_pretty(&journal).unwrap();
        assert_eq!(issued.name, format!("agent-commit-{KEY}.sha256"));
        assert_eq!(
            issued.value,
            format!("{}\n", crate::backup::manifest::bytes_sha256(&raw))
        );
        assert_eq!(issued.value.len(), 65);
        for text in ["owner", KEY, EPOCH, ".db", "backups", "private"] {
            assert!(!issued.value.contains(text));
        }
        for target in [
            &issued.name,
            &format!("backups/{}", issued.name),
            &format!("databases/{}", issued.name),
        ] {
            assert!(destination(root, &intent.manifest, target).is_err());
        }
        let mut attempted = 0;
        save(Some(issued), |_| {
            attempted += 1;
            false
        });
        assert_eq!(attempted, 1);
        save(None, |_| panic!("ineligible records cannot be written"));
    }

    #[test]
    fn r711_skip_uncommitted_unbound_incomplete_and_unrelated_restore_inputs_without_repairing_them()
     {
        let root = Path::new("owner");
        for n in 0..11 {
            let (mut i, mut j) = fixture(root);
            match n {
                0 => j.committed = false,
                1 => j.profile_generation = None,
                2 => j.agent_copies = None,
                3 => i.resumed_staging = Some("recovered".into()),
                4 => j.plugin_owners.push("other".into()),
                5 => j.entries[0].saved = root.join("override"),
                6 => j.entries[0].saved_sha256 = None,
                7 => i.manifest.files[1].path = "databases/notes.db".into(),
                8 => j.entries[2].path = root.join("notes.db-wal"),
                9 => {
                    j.entries[4].existed = false;
                    j.entries[4].saved_sha256 = None;
                }
                _ => j.agent_copies.as_mut().unwrap().directory = "restore-other".into(),
            }
            let before = serde_json::to_vec(&j).unwrap();
            assert!(record(root, &i, &j).is_none(), "{n}");
            assert_eq!(before, serde_json::to_vec(&j).unwrap());
        }
    }
}
