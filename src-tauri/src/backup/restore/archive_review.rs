//! Pin the user's reviewed inventory across the interactive Vault prompt.
//! A filename can be reused while the dialog is open, including by another
//! valid archive with a different Browser import decision. This fingerprint
//! is a stale-review guard. The normal verification and Vault checks remain.
use super::{BackupManifest, inspect_archive};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{io, path::Path};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveReview {
    #[serde(flatten)]
    manifest: BackupManifest,
    review_id: String,
}

impl ArchiveReview {
    pub(in crate::backup) fn inspect(path: &Path, password: Option<&str>) -> Result<Self, String> {
        let manifest = inspect_archive(path, password)?;
        let review_id = fingerprint(&manifest)?;
        Ok(Self {
            manifest,
            review_id,
        })
    }
}

// Hash the verified typed manifest, including the member digests and plugin
// metadata, without making another full-sized JSON buffer or round-tripping
// native integers through JavaScript.
struct Fingerprint(Sha256);

impl io::Write for Fingerprint {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.update(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) fn fingerprint(manifest: &BackupManifest) -> Result<String, String> {
    let mut out = Fingerprint(Sha256::new());
    serde_json::to_writer(&mut out, manifest).map_err(|_| "Invalid backup manifest")?;
    Ok(hex::encode(out.0.finalize()))
}

pub(super) fn require_match(
    manifest: &BackupManifest,
    expected: Option<&str>,
) -> Result<(), String> {
    if let Some(id) = expected {
        if id.len() != 64 || id != fingerprint(manifest)? {
            return Err("BACKUP_REVIEW_CHANGED".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_matches_the_original_inventory_and_all_member_digests() {
        let mut manifest = BackupManifest::new("0.6.9".into(), "custom".into(), false);
        manifest.created_at = 42;
        manifest.add_file("browser/portable-v1.json".into(), "a".repeat(64), 250);
        manifest.add_file("databases/taomni.db".into(), "b".repeat(64), 4096);
        let reviewed = fingerprint(&manifest).unwrap();
        let reloaded = BackupManifest::from_json_bytes(&manifest.to_json_bytes().unwrap()).unwrap();
        assert_eq!(require_match(&reloaded, Some(&reviewed)), Ok(()));
        for index in 0..2 {
            let mut replacement = manifest.clone();
            replacement.files[index].sha256 = "c".repeat(64);
            assert_eq!(
                require_match(&replacement, Some(&reviewed)).unwrap_err(),
                "BACKUP_REVIEW_CHANGED"
            );
        }
        manifest.files.swap(0, 1);
        assert!(require_match(&manifest, Some(&reviewed)).is_err());
    }
}
