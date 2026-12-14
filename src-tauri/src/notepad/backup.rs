use super::{NotepadBackupContent, NotepadBackupEntry, notepad_root};
use crate::viewer::{HARD_TEXT_BYTES, path_io_error};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_BACKUPS_PER_DOC: usize = 10;

struct BucketState {
    last_ts: u128,
}

static BUCKET_LOCKS: LazyLock<Mutex<HashMap<String, Arc<Mutex<BucketState>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn bucket_mutex(bucket: &str) -> Arc<Mutex<BucketState>> {
    let mut map = BUCKET_LOCKS.lock().unwrap_or_else(|e| e.into_inner());
    Arc::clone(
        map.entry(bucket.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(BucketState { last_ts: 0 }))),
    )
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredBackupFile {
    entry: NotepadBackupEntry,
    content: String,
}

fn backups_dir(app_data_dir: &Path) -> PathBuf {
    notepad_root(app_data_dir).join("backups")
}

fn doc_bucket_name(doc_id: &str) -> String {
    hex::encode(Sha256::digest(doc_id.as_bytes()))
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn safe_id(raw: &str) -> Result<(), String> {
    if raw.is_empty()
        || raw.contains(['/', '\\', '\0'])
        || raw.contains("..")
        || !raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("permission: Invalid backup identifier".into());
    }
    Ok(())
}

fn max_existing_timestamp(dir: &Path) -> u128 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            if path.extension().and_then(|s| s.to_str()) != Some("json") {
                return None;
            }
            path.file_stem()?.to_str()?.parse::<u128>().ok()
        })
        .max()
        .unwrap_or(0)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn backup_write(
    app_data_dir: &Path,
    doc_id: &str,
    path: Option<&str>,
    name: &str,
    content: &str,
    encoding: &str,
    bom: bool,
    eol: &str,
    saved_hash: &str,
) -> Result<NotepadBackupEntry, String> {
    if content.len() as u64 > HARD_TEXT_BYTES {
        return Err("too_large: Backup content exceeds 20 MiB".into());
    }
    let bucket = doc_bucket_name(doc_id);
    let lock = bucket_mutex(&bucket);
    let mut bucket_state = lock.lock().unwrap_or_else(|e| e.into_inner());

    let dir = backups_dir(app_data_dir).join(&bucket);
    fs::create_dir_all(&dir).map_err(|e| path_io_error("create backup directory", e))?;

    let existing_max = max_existing_timestamp(&dir);
    let ts = now_millis()
        .max(bucket_state.last_ts.saturating_add(1))
        .max(existing_max.saturating_add(1));
    bucket_state.last_ts = ts;

    let id = format!("{bucket}__{ts}");
    let entry = NotepadBackupEntry {
        id: id.clone(),
        doc_id: doc_id.to_string(),
        path: path.map(ToString::to_string),
        name: name.to_string(),
        encoding: encoding.to_string(),
        bom,
        eol: eol.to_string(),
        saved_hash: saved_hash.to_string(),
        updated_at: now_secs(),
        size: content.len(),
    };
    let payload = serde_json::to_vec(&StoredBackupFile {
        entry: entry.clone(),
        content: content.to_string(),
    })
    .map_err(|e| format!("io: Serialize backup failed: {e}"))?;
    let file_path = dir.join(format!("{ts}.json"));
    let tmp = dir.join(format!(".{ts}-{}.tmp", uuid::Uuid::new_v4().simple()));
    fs::write(&tmp, payload).map_err(|e| path_io_error("write backup temp", e))?;
    crate::atomic_replace::retry(|| fs::rename(&tmp, &file_path)).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        path_io_error("commit backup file", e)
    })?;

    // Prune older snapshots beyond MAX_BACKUPS_PER_DOC
    if let Ok(entries) = fs::read_dir(&dir) {
        let mut files: Vec<(u128, PathBuf)> = entries
            .filter_map(|e| e.ok().map(|v| v.path()))
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
            .map(|p| {
                let order = p
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .and_then(|s| s.parse::<u128>().ok())
                    .unwrap_or(0);
                (order, p)
            })
            .collect();
        files.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        if files.len() > MAX_BACKUPS_PER_DOC {
            for (_, old) in &files[..files.len() - MAX_BACKUPS_PER_DOC] {
                let _ = fs::remove_file(old);
            }
        }
    }
    Ok(entry)
}

fn entry_ts_order(id: &str) -> u128 {
    id.split_once("__")
        .and_then(|(_, ts)| ts.parse::<u128>().ok())
        .unwrap_or(0)
}

pub(crate) fn backup_list(app_data_dir: &Path) -> Result<Vec<NotepadBackupEntry>, String> {
    let root = backups_dir(app_data_dir);
    if !root.exists() {
        return Ok(Vec::new());
    }
    let mut latest_per_doc: HashMap<String, NotepadBackupEntry> = HashMap::new();
    let dirs = fs::read_dir(&root).map_err(|e| path_io_error("read backup root", e))?;
    for bucket in dirs.flatten() {
        let path = bucket.path();
        if !path.is_dir() {
            continue;
        }
        let Ok(files) = fs::read_dir(&path) else {
            continue;
        };
        for file in files.flatten() {
            let fpath = file.path();
            if fpath.extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            let Ok(bytes) = fs::read(&fpath) else {
                continue;
            };
            let Ok(parsed) = serde_json::from_slice::<StoredBackupFile>(&bytes) else {
                continue;
            };
            latest_per_doc
                .entry(parsed.entry.doc_id.clone())
                .and_modify(|existing| {
                    let new_ts = entry_ts_order(&parsed.entry.id);
                    let old_ts = entry_ts_order(&existing.id);
                    if new_ts > old_ts
                        || (new_ts == old_ts
                            && parsed.entry.updated_at >= existing.updated_at
                            && parsed.entry.id > existing.id)
                    {
                        *existing = parsed.entry.clone();
                    }
                })
                .or_insert(parsed.entry);
        }
    }
    let mut list: Vec<NotepadBackupEntry> = latest_per_doc.into_values().collect();
    list.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then_with(|| entry_ts_order(&b.id).cmp(&entry_ts_order(&a.id)))
            .then_with(|| b.id.cmp(&a.id))
    });
    Ok(list)
}

pub(crate) fn backup_read(app_data_dir: &Path, id: &str) -> Result<NotepadBackupContent, String> {
    let (bucket, ts) = id
        .split_once("__")
        .ok_or_else(|| "not_found: Invalid backup id format".to_string())?;
    safe_id(bucket)?;
    safe_id(ts)?;
    let lock = bucket_mutex(bucket);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let target = backups_dir(app_data_dir)
        .join(bucket)
        .join(format!("{ts}.json"));
    let bytes = fs::read(&target).map_err(|e| path_io_error("read backup file", e))?;
    let parsed: StoredBackupFile =
        serde_json::from_slice(&bytes).map_err(|e| format!("corrupt: Backup file corrupt: {e}"))?;
    Ok(NotepadBackupContent {
        entry: parsed.entry,
        content: parsed.content,
    })
}

pub(crate) fn backup_prune(app_data_dir: &Path, doc_id: &str) -> Result<(), String> {
    let bucket = doc_bucket_name(doc_id);
    let lock = bucket_mutex(&bucket);
    let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let dir = backups_dir(app_data_dir).join(&bucket);
    if !dir.exists() {
        return Ok(());
    }
    fs::remove_dir_all(&dir).map_err(|e| path_io_error("prune document backups", e))
}

pub(crate) fn save_backup_copy(
    app_data_dir: &Path,
    source_path: &str,
    mode: &str,
    custom_dir: Option<&str>,
) -> Result<Option<String>, String> {
    if mode == "none" {
        return Ok(None);
    }
    let src = Path::new(source_path);
    if !src.is_absolute() || !src.is_file() {
        return Err("not_found: Source file missing for backup".into());
    }
    let bytes = fs::read(src).map_err(|e| path_io_error("read source for backup", e))?;
    let name = src
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file.txt");
    let dest_dir = match custom_dir.map(str::trim).filter(|s| !s.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => notepad_root(app_data_dir).join("save-backups"),
    };
    fs::create_dir_all(&dest_dir).map_err(|e| path_io_error("create save backup dir", e))?;
    let backup_name = if mode == "verbose" {
        format!("{name}.{}.bak", now_millis())
    } else {
        format!("{name}.bak")
    };
    let dest = dest_dir.join(backup_name);
    fs::write(&dest, bytes).map_err(|e| path_io_error("write save backup copy", e))?;
    Ok(Some(dest.to_string_lossy().into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn rapid_same_millisecond_writes_produce_strictly_increasing_ids_and_list_returns_latest() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut ids = Vec::new();
        for i in 0..15 {
            let entry = backup_write(
                dir.path(),
                "doc-rapid-same-ms",
                Some("/tmp/rapid.txt"),
                "rapid.txt",
                &format!("version-{i}"),
                "UTF-8",
                false,
                "LF",
                "h0",
            )
            .expect("write");
            ids.push(entry.id);
        }
        // Strictly increasing IDs with zero collisions.
        for pair in ids.windows(2) {
            assert!(
                entry_ts_order(&pair[1]) > entry_ts_order(&pair[0]),
                "non-monotonic ids: {} -> {}",
                pair[0],
                pair[1]
            );
        }
        let listed = backup_list(dir.path()).expect("list");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, *ids.last().unwrap());
        let read = backup_read(dir.path(), &listed[0].id).expect("read");
        assert_eq!(read.content, "version-14");
    }

    #[test]
    fn concurrent_write_and_prune_coordinate_safely_within_doc_bucket() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().to_path_buf();
        let doc_id = "doc-concurrent-bucket";

        let r1 = root.clone();
        let writer = thread::spawn(move || {
            for i in 0..20 {
                let _ = backup_write(
                    &r1,
                    doc_id,
                    None,
                    "u.txt",
                    &format!("payload-{i}"),
                    "UTF-8",
                    false,
                    "LF",
                    "",
                );
            }
        });
        let r2 = root.clone();
        let pruner = thread::spawn(move || {
            for _ in 0..10 {
                let _ = backup_prune(&r2, doc_id);
            }
        });
        writer.join().expect("writer");
        pruner.join().expect("pruner");

        // Final prune leaves no recoverable backups for the document.
        backup_prune(&root, doc_id).expect("final prune");
        assert!(backup_list(&root).expect("list").is_empty());

        // Writing after final prune succeeds and reads back cleanly.
        let after = backup_write(
            &root,
            doc_id,
            None,
            "u.txt",
            "after-prune",
            "UTF-8",
            false,
            "LF",
            "",
        )
        .expect("write after prune");
        assert_eq!(
            backup_read(&root, &after.id).expect("read").content,
            "after-prune"
        );
    }
}
