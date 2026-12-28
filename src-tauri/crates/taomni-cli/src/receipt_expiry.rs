// Scavenge only the private bucket of a newly created proof. Queries never
// delete or execute. Concurrent collectors cannot remove a reused filename.
use super::*;

pub(super) fn expired(name: &str, bytes: &[u8], now: u64) -> bool {
    let Ok(record) = serde_json::from_slice::<Record>(bytes) else {
        return false;
    };
    now.saturating_sub(record.created) >= DAY
        && record.created > 0
        && record.secret.len() == 64
        && record.secret.bytes().all(|b| b.is_ascii_hexdigit())
        && record.binding.args_hash.len() == 64
        && record
            .binding
            .args_hash
            .bytes()
            .all(|b| b.is_ascii_hexdigit())
        && !record.binding.instance_id.is_empty()
        && !record.binding.generation.is_empty()
        && !record.binding.request_id.is_empty()
        && !record.binding.command.is_empty()
        && proof_name(&record.binding) == name
        && serde_json::to_vec(&record).is_ok_and(|canonical| canonical == bytes)
}

#[cfg(unix)]
pub(super) fn remove(path: &Path, name: &str, now: u64) -> io::Result<bool> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    file.try_lock().map_err(io::Error::from)?;
    let original = file.metadata()?;
    if !expired(name, &load_handle(&file)?, now) {
        return Ok(false);
    }
    let current = path.symlink_metadata()?;
    if current.is_file()
        && current.nlink() == 1
        && (current.dev(), current.ino()) == (original.dev(), original.ino())
    {
        std::fs::remove_file(path)?;
        return Ok(true);
    }
    Ok(false)
}

#[cfg(windows)]
pub(super) fn remove(path: &Path, name: &str, now: u64) -> io::Result<bool> {
    taomni_profile_locks::windows_private_files::remove_private_if(path, MAX, |bytes| {
        expired(name, bytes, now)
    })
}

pub(super) fn collect(bucket: &Path, current: &str, now: u64) {
    let Ok(entries) = std::fs::read_dir(bucket) else {
        return;
    };
    for item in entries.take(256).flatten() {
        let Ok(name) = item.file_name().into_string() else {
            continue;
        };
        if name != current
            && name.starts_with(&current[..2])
            && name.len() == 69
            && name.ends_with(".json")
            && item.file_type().is_ok_and(|kind| kind.is_file())
        {
            let _ = remove(&item.path(), &name, now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (String, Vec<u8>) {
        let record = Record {
            binding: RequestProof {
                instance_id: "core".into(),
                generation: "gen".into(),
                request_id: "req".into(),
                args_hash: "b".repeat(64),
                command: "task.list".into(),
            },
            secret: "a".repeat(64),
            created: 100,
        };
        (
            proof_name(&record.binding),
            serde_json::to_vec(&record).unwrap(),
        )
    }

    #[test]
    fn r70_expiry_requires_matching_canonical_proof_and_full_lifetime() {
        let (name, data) = fixture();
        assert!(!expired(&name, &data, 0));
        assert!(!expired(&name, &data, DAY + 99));
        assert!(expired(&name, &data, DAY + 100));
        assert!(!expired("other.json", &data, DAY + 100));
        assert!(!expired(&name, b"{}", DAY + 100));
        let mut changed = data;
        changed.push(b' ');
        assert!(!expired(&name, &changed, DAY + 100));
    }

    #[cfg(unix)]
    #[test]
    fn r70_bucket_collection_preserves_links_foreign_files_and_current_proof() {
        let bucket =
            ensure_private_dir(std::env::temp_dir().join(Uuid::new_v4().to_string())).unwrap();
        let (name, bytes) = fixture();
        let path = bucket.join(&name);
        let other = format!("{}{}.json", &name[..2], "c".repeat(62));
        let link = bucket.join("linked");
        create(&path, &bytes).unwrap();
        create(&bucket.join(&other), &bytes).unwrap();
        std::fs::hard_link(&path, &link).unwrap();
        collect(&bucket, &other, DAY + 100);
        assert!(path.is_file());
        std::fs::remove_file(link).unwrap();
        collect(&bucket, &name, DAY + 100);
        assert!(path.is_file());
        collect(&bucket, &other, DAY + 99);
        assert!(path.is_file());
        collect(&bucket, &other, DAY + 100);
        assert!(!path.exists());
        assert_eq!(load(&bucket.join(&other)).unwrap(), bytes);
        std::fs::remove_file(bucket.join(other)).unwrap();
        std::fs::remove_dir(bucket).unwrap();
    }
}
