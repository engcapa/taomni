//! Distinguish an inline public document from the independently pinned
//! workspace contract. Store only source identities and commitments.
use super::{Confirmation, Result, Source, denied, stale};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

const MAX_FILES: usize = 8;
const MAX_TOTAL: usize = 32 * 1024;

#[derive(Clone)]
pub(super) struct Item {
    source: Source,
    bytes: usize,
}

#[derive(Clone)]
pub(super) enum Material {
    Inline(Source),
    Snapshot { files: Vec<Item>, digest: String },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Consent {
    ordinal: usize,
    digest: String,
    confirmed: bool,
}

#[derive(Serialize)]
struct Entry<'a> {
    ordinal: usize,
    text: &'a str,
}

#[derive(Serialize)]
struct Snapshot<'a> {
    version: u8,
    entries: Vec<Entry<'a>>,
}

pub(super) struct Frame {
    pub block: String,
    pub snapshot: Option<Zeroizing<Vec<u8>>>,
}

impl Material {
    pub fn capture(
        root: &Path,
        profile: &Path,
        paths: &[PathBuf],
        epoch: u64,
        snapshot: bool,
    ) -> Result<(Self, Value)> {
        if !snapshot {
            let [path] = paths else { return Err(denied()) };
            let (source, text) = Source::capture(root, profile, path, epoch)?;
            let receipt = json!({"relative":source.relative,"text":text.as_str(),"bytes":text.len(),"digest":source.digest});
            return Ok((Self::Inline(source), receipt));
        }
        if !(2..=MAX_FILES).contains(&paths.len()) {
            return Err(denied());
        }
        let mut files: Vec<Item> = Vec::with_capacity(paths.len());
        let mut visible = Vec::with_capacity(paths.len());
        let mut proof = Vec::with_capacity(paths.len());
        let mut seen = BTreeSet::new();
        let mut names = BTreeSet::new();
        let mut total = 0;
        for (index, path) in paths.iter().enumerate() {
            let (source, text) = Source::capture(root, profile, path, epoch)?;
            let bytes = text.len();
            total += bytes;
            if total > MAX_TOTAL
                || files
                    .first()
                    .is_some_and(|entry| entry.source.root_id != source.root_id)
                || !seen.insert(source.identity.clone())
                || !names.insert(source.relative.to_lowercase())
                || text
                    .chars()
                    .any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
            {
                return Err(denied());
            }
            let ordinal = index + 1;
            proof.push(json!([ordinal, source.relative, bytes, source.digest]));
            visible.push(
                json!({"ordinal":ordinal,"relative":source.relative,"bytes":bytes,
                "digest":source.digest,"text":text.as_str()}),
            );
            files.push(Item { source, bytes });
        }
        // Re-open the complete ordered set while it still belongs to this
        // preview. The same reconstruction is required again at every gate.
        let digest = hex::encode(Sha256::digest(
            json!(["taomni.acp.workspace.v1", proof]).to_string(),
        ));
        let material = Self::Snapshot {
            files,
            digest: digest.clone(),
        };
        material.verify(root, profile, epoch)?;
        Ok((
            material,
            json!({"entries":visible,"bytes":total,"digest":digest}),
        ))
    }

    pub fn consent(&self, c: &Confirmation, snapshot: bool) -> bool {
        match (self, snapshot, c.entries.as_deref()) {
            (Self::Inline(source), false, None) => source.digest == c.digest,
            (Self::Snapshot { files, digest }, true, Some(rows)) => {
                files.len() == rows.len()
                    && *digest == c.digest
                    && rows
                        .iter()
                        .zip(files)
                        .enumerate()
                        .all(|(i, (consent, file))| {
                            consent.confirmed
                                && consent.ordinal == i + 1
                                && consent.digest == file.source.digest
                        })
            }
            _ => false,
        }
    }

    pub fn count(&self) -> usize {
        match self {
            Self::Inline(_) => 1,
            Self::Snapshot { files, .. } => files.len(),
        }
    }

    pub fn verify(&self, root: &Path, profile: &Path, epoch: u64) -> Result<()> {
        match self {
            Self::Inline(source) => {
                source.read(root, profile, epoch)?;
            }
            Self::Snapshot { files, .. } => {
                for entry in files {
                    if entry.source.read(root, profile, epoch)?.len() != entry.bytes {
                        return Err(stale());
                    }
                }
            }
        }
        Ok(())
    }

    pub fn frame(&self, root: &Path, profile: &Path, epoch: u64, mac: bool) -> Result<Frame> {
        match self {
            Self::Inline(source) => {
                let text = source.read(root, profile, epoch)?;
                Ok(Frame {
                    block: json!({"untrustedPublicText":text.as_str()}).to_string(),
                    snapshot: None,
                })
            }
            Self::Snapshot { files, .. } => {
                let texts = files
                    .iter()
                    .map(|item| item.source.read(root, profile, epoch))
                    .collect::<Result<Vec<_>>>()?;
                let snapshot = Snapshot {
                    version: 1,
                    entries: texts
                        .iter()
                        .enumerate()
                        .map(|(i, text)| Entry {
                            ordinal: i + 1,
                            text: text.as_str(),
                        })
                        .collect(),
                };
                let bytes = Zeroizing::new(serde_json::to_vec(&snapshot).map_err(|_| denied())?);
                if bytes.len() > 128 * 1024 {
                    return Err(denied());
                }
                let hash = hex::encode(Sha256::digest(bytes.as_slice()));
                let block = if mac {
                    json!({"untrustedReadOnlyWorkspace":{
                        "version":1, "descriptor":3, "count":files.len(), "sha256":hash
                    }})
                } else {
                    json!({"untrustedReadOnlyWorkspace":{
                        "version":1, "file":"reviewed-workspace.json", "count":files.len(), "sha256":hash
                    }})
                }.to_string();
                Ok(Frame {
                    block,
                    snapshot: Some(bytes),
                })
            }
        }
    }
}

pub(in crate::orchestration) fn receipt(params: &Value, result: &mut Value) {
    let Some(c) = params.get("acpDocumentReview") else {
        return;
    };
    result["acpDocumentReviewed"] = json!(true);
    if let (Some(files), Some(ticket)) = (c["entries"].as_array(), c["review"].as_str()) {
        result["acpWorkspaceReviewed"] =
            json!({"files":files.len(),"reviewRef":super::reference(ticket)});
    }
}

#[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
impl super::Reviews {
    // Register under the admission guard immediately before delivery.
    // A later Vault lock can signal this process without waiting for a pipe
    // write, holding the actor mutex or keeping the process alive.
    pub(in crate::orchestration) fn track_snapshot(
        &self,
        stop: &std::sync::Weak<super::SnapshotRevocation>,
    ) -> bool {
        let Ok(mut active) = self.published.lock() else {
            return false;
        };
        active.retain(|entry| entry.strong_count() != 0);
        if stop.strong_count() == 0
            || active.len() >= super::MAX_PENDING
            || active.iter().any(|v| v.ptr_eq(stop))
        {
            return false;
        }
        active.push(stop.clone());
        true
    }

    pub(super) fn stop_snapshots(&self) {
        let entries =
            std::mem::take(&mut *self.published.lock().unwrap_or_else(|e| e.into_inner()));
        for active in entries {
            if let Some(process) = active.upgrade() {
                process.request_stop();
            }
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", all(test, not(windows))))]
pub(in crate::orchestration) struct SnapshotRevocation {
    stopped: std::sync::Arc<std::sync::atomic::AtomicBool>,
    sender: std::sync::Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
}

#[cfg(any(target_os = "macos", target_os = "linux", all(test, not(windows))))]
impl SnapshotRevocation {
    pub(in crate::orchestration) fn pair(
        stopped: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> (std::sync::Arc<Self>, tokio::sync::oneshot::Receiver<()>) {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let stop = Self {
            stopped,
            sender: std::sync::Mutex::new(Some(tx)),
        };
        (std::sync::Arc::new(stop), rx)
    }

    fn request_stop(&self) {
        self.stopped
            .store(true, std::sync::atomic::Ordering::Release);
        if let Some(tx) = self.sender.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = tx.send(());
        }
    }
}
