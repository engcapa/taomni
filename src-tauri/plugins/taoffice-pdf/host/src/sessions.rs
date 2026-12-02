use crate::edits::{self, Action};
use base64::{Engine, engine::general_purpose::STANDARD};
use pdfcraft_engine::{DocId, Edit, Session};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, hash_map::Entry},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use taomni_plugin_api::{ErrorCode, RpcError};
use taomni_plugin_sdk::{Operation, PluginHandler};
use uuid::Uuid;

#[cfg(test)]
mod tests;

const MAX_BYTES: usize = 512 << 20;
const CHUNK_BYTES: usize = 768 << 10;
const MAX_HANDLES: usize = 6;
const MAX_PAGES: usize = 2500;
const IDLE: Duration = Duration::from_secs(20 * 60);

#[derive(Default)]
pub(super) struct Documents(Mutex<HashMap<Uuid, Handle>>);

struct Handle {
    seen: Instant,
    state: State,
}

enum State {
    Upload { expected: usize, bytes: Vec<u8> },
    Open(Box<Editor>),
}

struct Editor {
    engine: Session,
    document: DocId,
    revision: u64,
    page_order: Vec<u64>,
    undo: Vec<HistoryEntry>,
    redo: Vec<HistoryEntry>,
    snapshot: Option<Snapshot>,
    extraction: Option<Snapshot>,
    full_rewrite: bool,
}

struct HistoryEntry {
    pages: Vec<u64>,
    full_rewrite: bool,
}

struct Snapshot {
    id: Uuid,
    revision: u64,
    bytes: Arc<Vec<u8>>,
}

#[derive(Deserialize)]
struct Key {
    id: Uuid,
}

#[derive(Deserialize)]
struct Begin {
    id: Uuid,
    size: usize,
}

#[derive(Deserialize)]
struct Append {
    id: Uuid,
    offset: usize,
    data: String,
}

#[derive(Deserialize)]
struct Open {
    id: Uuid,
    name: String,
    password: Option<String>,
}

#[derive(Deserialize)]
struct Apply {
    id: Uuid,
    revision: u64,
    actions: Vec<Action>,
}

#[derive(Deserialize)]
struct History {
    id: Uuid,
    revision: u64,
    redo: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SnapshotKey {
    id: Uuid,
    snapshot_id: Uuid,
    revision: u64,
}

#[derive(Deserialize)]
struct Chunk {
    #[serde(flatten)]
    key: SnapshotKey,
    offset: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Extract {
    #[serde(flatten)]
    key: SnapshotKey,
    page_ids: Vec<u64>,
}

fn invalid(message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::InvalidParams, message)
}

fn request<T: DeserializeOwned>(params: Option<Value>) -> Result<T, RpcError> {
    serde_json::from_value(params.unwrap_or(Value::Null))
        .map_err(|_| invalid("Invalid PDF request"))
}

impl PluginHandler for Documents {
    fn invoke(
        &self,
        operation: &Operation,
        method: &str,
        params: Option<Value>,
    ) -> Result<Value, RpcError> {
        operation.check_current()?;
        let mut documents = self
            .0
            .lock()
            .map_err(|_| RpcError::from_code(ErrorCode::InternalError))?;
        operation.check_current()?;
        documents.retain(|_, handle| {
            !matches!(handle.state, State::Upload { .. }) || handle.seen.elapsed() < IDLE
        });
        match method {
            "pdf/begin" => {
                let Begin { id, size } = request(params)?;
                if size == 0 || size > MAX_BYTES || documents.len() >= MAX_HANDLES {
                    return Err(invalid(
                        "PDF input is limited to 512 MiB and six active sessions",
                    ));
                }
                let Entry::Vacant(entry) = documents.entry(id) else {
                    return Err(invalid("PDF session already exists"));
                };
                entry.insert(Handle {
                    seen: Instant::now(),
                    state: State::Upload {
                        expected: size,
                        bytes: Vec::new(),
                    },
                });
            }
            "pdf/append" => {
                let Append { id, offset, data } = request(params)?;
                let State::Upload { expected, bytes } = state(&mut documents, id)? else {
                    return Err(invalid("PDF upload has finished"));
                };
                if offset != bytes.len() || data.len() > CHUNK_BYTES.div_ceil(3) * 4 {
                    return Err(invalid("Unexpected PDF upload offset or chunk length"));
                }
                let chunk = STANDARD
                    .decode(data)
                    .map_err(|_| invalid("Invalid PDF upload chunk"))?;
                if chunk.is_empty() || chunk.len() > CHUNK_BYTES || offset + chunk.len() > *expected
                {
                    return Err(invalid("The PDF upload exceeds its announced length"));
                }
                bytes.extend(chunk);
            }
            "pdf/open" => {
                let Open { id, name, password } = request(params)?;
                if name.is_empty()
                    || name.len() > 300
                    || password.as_ref().is_some_and(|value| value.len() > 1024)
                {
                    return Err(invalid("Invalid PDF document metadata"));
                }
                let State::Upload { expected, bytes } = state(&mut documents, id)? else {
                    return Err(invalid("PDF is already open"));
                };
                if bytes.len() != *expected {
                    return Err(invalid("Incomplete PDF upload"));
                }
                let editor = Editor::open(name, bytes, password.as_deref())?;
                operation.check_current()?;
                let info = editor.describe()?;
                *state(&mut documents, id)? = State::Open(Box::new(editor));
                return Ok(info);
            }
            "pdf/apply" => {
                let Apply {
                    id,
                    revision,
                    actions,
                } = request(params)?;
                return editor(&mut documents, id)?.apply(revision, actions);
            }
            "pdf/history" => {
                let History { id, revision, redo } = request(params)?;
                return editor(&mut documents, id)?.history(revision, redo);
            }
            "pdf/snapshot" => {
                let key: SnapshotKey = request(params)?;
                return editor(&mut documents, key.id)?.snapshot(key, operation);
            }
            "pdf/extract" => {
                let Extract { key, page_ids } = request(params)?;
                return editor(&mut documents, key.id)?.extract(key, page_ids, operation);
            }
            "pdf/releaseExtract" => {
                let key: SnapshotKey = request(params)?;
                let editor = editor(&mut documents, key.id)?;
                if matching_snapshot(&editor.extraction, &key).is_some() {
                    editor.extraction = None;
                }
            }
            "pdf/readChunk" => {
                let Chunk { key, offset } = request(params)?;
                let editor = editor(&mut documents, key.id)?;
                let snapshot = matching_snapshot(&editor.extraction, &key)
                    .map_or_else(|| editor.find_snapshot(&key), Ok)?;
                let end = offset.saturating_add(CHUNK_BYTES).min(snapshot.bytes.len());
                if offset >= end {
                    return Err(invalid("PDF chunk offset is out of bounds"));
                }
                return Ok(json!({ "data": STANDARD.encode(&snapshot.bytes[offset..end]) }));
            }
            "pdf/markSaved" => {
                let key: SnapshotKey = request(params)?;
                return editor(&mut documents, key.id)?.mark_saved(key);
            }
            "pdf/close" => {
                let Key { id } = request(params)?;
                documents.remove(&id);
            }
            _ => return Err(RpcError::from_code(ErrorCode::MethodNotFound)),
        }
        Ok(Value::Null)
    }
}

fn state(documents: &mut HashMap<Uuid, Handle>, id: Uuid) -> Result<&mut State, RpcError> {
    let handle = documents
        .get_mut(&id)
        .ok_or_else(|| invalid("PDF session has closed"))?;
    handle.seen = Instant::now();
    Ok(&mut handle.state)
}

fn editor(documents: &mut HashMap<Uuid, Handle>, id: Uuid) -> Result<&mut Editor, RpcError> {
    match state(documents, id)? {
        State::Open(editor) => Ok(editor),
        State::Upload { .. } => Err(invalid("PDF must finish opening")),
    }
}

impl Editor {
    fn open(name: String, bytes: &[u8], password: Option<&str>) -> Result<Self, RpcError> {
        let mut engine = Session::default();
        let document = engine
            .open(name, None, Arc::new(bytes.to_vec()), password)
            .map_err(|error| invalid(error.to_string()))?;
        let count = engine
            .get(document)
            .ok_or_else(|| invalid("Cannot open PDF"))?
            .info
            .pages
            .len();
        if count == 0 || count > MAX_PAGES {
            return Err(invalid("PDF exceeds the supported page count"));
        }
        Ok(Self {
            engine,
            document,
            revision: 0,
            page_order: (1..=count as u64).collect(),
            undo: Vec::new(),
            redo: Vec::new(),
            snapshot: None,
            extraction: None,
            full_rewrite: false,
        })
    }

    fn describe(&self) -> Result<Value, RpcError> {
        let current = self
            .engine
            .get(self.document)
            .ok_or_else(|| invalid("PDF session has closed"))?;
        Ok(json!({
            "revision": self.revision,
            "pageIds": self.page_order,
            "readOnlyReason": current.read_only_reason,
            "signed": current.is_signed(),
            "encrypted": current.security_summary().is_some(),
            "canFill": current.allows_form_filling(),
            "canAssemble": current.allows_assembly(),
            "canExtract": current.allows_page_extraction(),
            "canAnnotate": current.allows_annotation(),
            "canModify": current.allows_modification(),
            "redactionMarks": current.redaction_marks(),
            "dirty": current.dirty,
            "canUndo": current.can_undo().is_some(),
            "canRedo": current.can_redo().is_some(),
        }))
    }

    fn check_revision(&self, revision: u64) -> Result<(), RpcError> {
        if revision != self.revision {
            return Err(invalid("The PDF edit revision is stale"));
        }
        Ok(())
    }

    fn apply(&mut self, revision: u64, actions: Vec<Action>) -> Result<Value, RpcError> {
        self.check_revision(revision)?;
        let document = self
            .engine
            .get(self.document)
            .ok_or_else(|| invalid("PDF session has closed"))?;
        if document.is_signed() || !document.editable() {
            return Err(invalid("This PDF is read-only"));
        }
        let mut pages = self.page_order.clone();
        let (edits, full_rewrite) = edits::translate(actions, &mut pages).map_err(invalid)?;
        if !edits.is_empty() {
            self.engine
                .apply(
                    self.document,
                    Edit::Batch {
                        label: "PDF edit".into(),
                        edits,
                    },
                )
                .map_err(|error| invalid(error.to_string()))?;
            self.undo.push(HistoryEntry {
                pages: std::mem::replace(&mut self.page_order, pages),
                full_rewrite: self.full_rewrite,
            });
            if self.undo.len() > 100 {
                self.undo.remove(0);
            }
            self.redo.clear();
            self.full_rewrite |= full_rewrite;
            self.revision += 1;
        }
        self.describe()
    }

    fn history(&mut self, revision: u64, redo: bool) -> Result<Value, RpcError> {
        self.check_revision(revision)?;
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        if !from.is_empty() {
            let result = if redo {
                self.engine.redo(self.document)
            } else {
                self.engine.undo(self.document)
            };
            result.map_err(|error| invalid(error.to_string()))?;
            let previous = from.pop().expect("checked above");
            to.push(HistoryEntry {
                pages: std::mem::replace(&mut self.page_order, previous.pages),
                full_rewrite: self.full_rewrite,
            });
            self.full_rewrite = previous.full_rewrite;
            self.revision += 1;
        }
        self.describe()
    }

    fn snapshot(&mut self, key: SnapshotKey, operation: &Operation) -> Result<Value, RpcError> {
        self.check_revision(key.revision)?;
        if let Ok(snapshot) = self.find_snapshot(&key) {
            return Ok(json!({ "size": snapshot.bytes.len() }));
        }
        let bytes = self.candidate_bytes()?;
        operation.check_current()?;
        let size = bytes.len();
        self.snapshot = Some(Snapshot {
            id: key.snapshot_id,
            revision: key.revision,
            bytes,
        });
        Ok(json!({ "size": size }))
    }

    fn candidate_bytes(&self) -> Result<Arc<Vec<u8>>, RpcError> {
        if self.full_rewrite
            && self
                .engine
                .get(self.document)
                .and_then(|document| document.redaction_elsewhere())
                .is_some_and(|remaining| remaining.total() > 0 || remaining.unsearched)
        {
            return Err(invalid(
                "The PDF still contains redacted information in bookmarks, attachments, comments or metadata. Remove those references before saving.",
            ));
        }
        let bytes = if self.full_rewrite {
            self.engine.save_full_bytes(self.document)
        } else {
            self.engine.save_bytes(self.document)
        }
        .map_err(|error| invalid(error.to_string()))?;
        if bytes.is_empty() || bytes.len() > MAX_BYTES {
            return Err(invalid("PDF candidates are limited to 512 MiB"));
        }
        self.engine
            .check_save(self.document, &bytes)
            .map_err(|error| invalid(error.to_string()))?;
        Ok(bytes)
    }

    fn find_snapshot(&self, key: &SnapshotKey) -> Result<&Snapshot, RpcError> {
        matching_snapshot(&self.snapshot, key)
            .ok_or_else(|| invalid("The requested PDF snapshot is unavailable"))
    }

    fn extract(
        &mut self,
        key: SnapshotKey,
        page_ids: Vec<u64>,
        operation: &Operation,
    ) -> Result<Value, RpcError> {
        self.check_revision(key.revision)?;
        let bytes = self.extracted_bytes(&page_ids)?;
        operation.check_current()?;
        let size = bytes.len();
        self.extraction = Some(Snapshot {
            id: key.snapshot_id,
            revision: key.revision,
            bytes,
        });
        Ok(json!({ "size": size }))
    }

    fn extracted_bytes(&self, page_ids: &[u64]) -> Result<Arc<Vec<u8>>, RpcError> {
        let document = self
            .engine
            .get(self.document)
            .ok_or_else(|| invalid("PDF session has closed"))?;
        if document.is_signed() || !document.allows_page_extraction() {
            return Err(invalid("The PDF does not allow page extraction"));
        }
        let indices = edits::page_indices(&self.page_order, page_ids).map_err(invalid)?;
        let bytes = self
            .engine
            .extract(self.document, &indices)
            .map_err(|error| invalid(error.to_string()))?;
        if bytes.is_empty() || bytes.len() > MAX_BYTES {
            return Err(invalid("PDF extracts are limited to 512 MiB"));
        }
        Ok(bytes)
    }

    fn mark_saved(&mut self, key: SnapshotKey) -> Result<Value, RpcError> {
        self.check_revision(key.revision)?;
        let bytes = self.find_snapshot(&key)?.bytes.clone();
        self.engine
            .mark_saved(self.document, bytes, None)
            .map_err(|error| invalid(error.to_string()))?;
        self.full_rewrite = false;
        self.describe()
    }
}

fn matching_snapshot<'a>(slot: &'a Option<Snapshot>, key: &SnapshotKey) -> Option<&'a Snapshot> {
    slot.as_ref()
        .filter(|entry| entry.id == key.snapshot_id && entry.revision == key.revision)
}
