//! The only copy of earlier text remains in the original, trigger-guarded
//! Notes receipt. Agent retains bounded positions and byte lengths, linked
//! to the decisions that originally authorized those exact public bodies.
//! No serialized payload or historical decision can be used as a ticket.
use super::ledger::{Decision, Record};
use super::*;
use rusqlite::params;
use zeroize::Zeroize;

#[path = "timeline.rs"]
mod timeline;
pub(in super::super) use timeline::Selection;

// Absent preserves the v2 wire. An explicit null is not an older grant.
pub(super) fn provided<'de, D, T>(de: D) -> std::result::Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(de).map(Some)
}

const LIMIT: usize = 4;
const CAP: usize = 16 * 1024;

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Entry {
    version: String,
    updated: i64,
    bytes: u16,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Archive {
    // A single v1 predecessor can be imported only after reading it
    // from the original Notes receipt and validating its old decision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    inherited_bytes: Option<u16>,
    entries: Vec<Entry>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "provided"
    )]
    future: Option<Vec<Entry>>,
}

fn total(entries: &[Entry]) -> usize {
    entries.iter().map(|v| usize::from(v.bytes)).sum()
}

fn bounds(len: usize) -> Result<u16> {
    if !(1..=CAP).contains(&len) {
        return Err(denied());
    }
    u16::try_from(len).map_err(|_| denied())
}

impl Archive {
    pub(super) fn count(&self) -> usize {
        self.entries.len()
    }
    pub(super) fn timeline(&self) -> bool {
        self.future.is_some()
    }
    pub(super) fn redo_count(&self) -> usize {
        self.later().len()
    }
    fn later(&self) -> &[Entry] {
        self.future.as_deref().unwrap_or_default()
    }
    pub(super) fn validate(&self) -> Result<()> {
        if self.entries.len() + self.redo_count() > LIMIT
            || total(&self.entries) + total(self.later()) > CAP
            || self
                .inherited_bytes
                .is_some_and(|n| !(1..=CAP).contains(&usize::from(n)))
        {
            return Err(denied());
        }
        let mut seen = std::collections::BTreeSet::new();
        for frame in self.entries.iter().chain(self.later()) {
            if !uuid(&frame.version)
                || !seen.insert(&frame.version)
                || frame.updated <= 0
                || frame.bytes == 0
            {
                return Err(denied());
            }
        }
        Ok(())
    }
}

fn original(decision: &Decision, legacy: Option<u16>) -> Result<Vec<Entry>> {
    match (decision, legacy) {
        (Decision::Revision(r), Some(bytes)) if r.history.is_none() && r.mode == Mode::Update => {
            bounds(usize::from(bytes))?;
            Ok(vec![Entry {
                version: r.prior.clone(),
                updated: r.old_updated_at,
                bytes,
            }])
        }
        (Decision::Revision(r), None) if r.history.is_some() => {
            let archive = r.history.as_ref().ok_or_else(denied)?;
            archive.validate()?;
            Ok(archive.entries.clone())
        }
        (Decision::Revision(r), None) if r.mode == Mode::Undo => Ok(vec![]),
        (Decision::Original(g), None) if g.creates() => Ok(vec![]),
        _ => Err(denied()),
    }
}

fn transition(
    previous: &Decision,
    mode: Mode,
    updated: i64,
    bytes: usize,
    legacy: Option<u16>,
    timeline: bool,
) -> Result<Archive> {
    if timeline {
        return timeline::advance(previous, mode, updated, bytes, legacy);
    }
    if previous.timeline() {
        return Err(denied());
    }
    let mut entries = original(previous, legacy)?;
    match mode {
        Mode::Update => {
            entries.insert(
                0,
                Entry {
                    version: previous.id().to_owned(),
                    updated,
                    bytes: bounds(bytes)?,
                },
            );
            // Never split or skip a predecessor. Retain the longest
            // contiguous prefix that fits the original private column.
            while entries.len() > LIMIT || total(&entries) > CAP {
                entries.pop().ok_or_else(denied)?;
            }
        }
        Mode::Undo => {
            if entries.is_empty() {
                return Err(denied());
            }
            entries.remove(0);
        }
        Mode::Redo => return Err(denied()),
    }
    let archive = Archive {
        entries,
        inherited_bytes: legacy,
        future: None,
    };
    archive.validate()?;
    Ok(archive)
}

// Validate every transition in the original decision chain independently.
// An old one-level decision cannot follow a multi-level operation, even
// when the current public body is identical to a previously used one.
pub(super) fn link(saved: &Record, prior: &Decision) -> Result<()> {
    let Some(archive) = &saved.history else {
        return if prior.tracked() || saved.mode == Mode::Redo {
            Err(denied())
        } else {
            Ok(())
        };
    };
    let bytes = if archive.timeline() && saved.mode == Mode::Undo {
        archive.later().first()
    } else {
        archive.entries.first()
    }
    .map_or(0, |e| usize::from(e.bytes));
    if *archive
        != transition(
            prior,
            saved.mode,
            saved.old_updated_at,
            bytes,
            archive.inherited_bytes,
            archive.timeline(),
        )?
    {
        return Err(denied());
    }
    Ok(())
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Layer {
    version_id: String,
    authorized_at_ms: i64,
    bytes: u16,
}

// Bound the echoed list before allocating for arbitrary incoming records.
// The saved archive is independently bounded by the existing settings
// read limit and checked again against the preceding decision.
fn limited<'de, D: serde::Deserializer<'de>>(de: D) -> std::result::Result<Vec<Layer>, D::Error> {
    struct Layers;
    impl<'de> serde::de::Visitor<'de> for Layers {
        type Value = Vec<Layer>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("up to four local versions")
        }
        fn visit_seq<S: serde::de::SeqAccess<'de>>(
            self,
            mut items: S,
        ) -> std::result::Result<Self::Value, S::Error> {
            let mut out = Vec::with_capacity(LIMIT);
            while let Some(layer) = items.next_element::<Layer>()? {
                if out.len() == LIMIT
                    || !uuid(&layer.version_id)
                    || layer.authorized_at_ms <= 0
                    || bounds(usize::from(layer.bytes)).is_err()
                {
                    return Err(serde::de::Error::custom("invalid history"));
                }
                out.push(layer);
            }
            Ok(out)
        }
    }
    de.deserialize_seq(Layers)
}

// The exact projection is shown and echoed at commit. No older plaintext,
// arbitrary ID lookup, offset, chosen rollback depth or SQL is accepted.
#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in super::super) struct Projection {
    #[serde(deserialize_with = "limited")]
    entries: Vec<Layer>,
    bytes: usize,
    next_count: usize,
    next_bytes: usize,
    evicted: usize,
    max_count: usize,
    max_bytes: usize,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "provided"
    )]
    redo: Option<timeline::Forward>,
}

pub(super) struct Copies {
    raw: Option<Zeroizing<String>>,
    layers: Vec<Layer>,
    future: Vec<Layer>,
    legacy: Option<u16>,
}

struct Historical(NoteItem);
impl Drop for Historical {
    fn drop(&mut self) {
        self.0.body.zeroize();
        self.0.title.zeroize();
    }
}

impl Copies {
    pub(super) fn read(
        db: &Database,
        store: &OrchestrationStore,
        decision: &Decision,
        note: &NoteItem,
        epoch: u64,
    ) -> Result<Self> {
        let raw = if decision.has_copies() {
            let value: String = db
                .conn
                .query_row(
                    "SELECT revision_body FROM note_owner_copies
                     WHERE operation_id=?1 AND revision_id=?2 AND revision_open=1
                     AND length(CAST(revision_body AS BLOB)) BETWEEN 1 AND 16384",
                    params![decision.created_by(), decision.id()],
                    |row| row.get(0),
                )
                .map_err(|_| denied())?;
            Some(Zeroizing::new(value))
        } else {
            None
        };
        let text = raw.as_ref().map_or("", |s| s.as_str());
        let legacy = if decision.can_undo() && !decision.tracked() {
            Some(bounds(text.len())?)
        } else {
            None
        };
        let mut entries = original(decision, legacy)?;
        let earlier = entries.len();
        entries.extend_from_slice(timeline::future(decision));
        if total(&entries) != text.len()
            || earlier != decision.depth()
            || entries.len() != earlier + decision.redo_depth()
        {
            return Err(denied());
        }
        let mut layers = Vec::with_capacity(entries.len());
        let mut offset = 0usize;
        let mut newer = note.body.as_str();
        let mut at = decision.at();
        let mut prior = Historical(note.clone());
        for (position, entry) in entries.into_iter().enumerate() {
            if position == earlier {
                // Both lists start at the current note, not at the
                // oldest predecessor on the other side of the cursor.
                newer = note.body.as_str();
                at = decision.at();
            }
            let end = offset
                .checked_add(usize::from(entry.bytes))
                .ok_or_else(denied)?;
            let body = text.get(offset..end).ok_or_else(denied)?;
            let predecessor = Decision::load(store, &db.scope, &entry.version)?;
            prior.0.body.zeroize();
            prior.0.body.push_str(body);
            prior.0.updated_at = entry.updated;
            if predecessor.at() > at
                || predecessor.created_by() != decision.created_by()
                || body == newer
                || !source::writable(&prior.0.title, body, epoch)
                || !predecessor.matches(&prior.0)?
            {
                return Err(denied());
            }
            at = predecessor.at();
            layers.push(Layer {
                version_id: entry.version,
                authorized_at_ms: at,
                bytes: entry.bytes,
            });
            newer = body;
            offset = end;
        }
        let future = layers.split_off(earlier);
        Ok(Self {
            raw,
            layers,
            future,
            legacy,
        })
    }

    pub(super) fn previous(&self) -> Option<&str> {
        self.raw
            .as_ref()?
            .get(..usize::from(self.layers.first()?.bytes))
    }

    pub(super) fn raw(&self) -> Option<&str> {
        self.raw.as_ref().map(|s| s.as_str())
    }
}

impl Pending {
    fn next(&self) -> Result<Archive> {
        transition(
            &self.base.decision,
            self.mode,
            self.base.note.updated_at,
            self.base.note.body.len(),
            self.base.copies.legacy,
            self.edition == Edition::Timeline,
        )
    }

    pub(super) fn projection(&self) -> Result<Option<Projection>> {
        if self.edition == Edition::Single {
            return Ok(None);
        }
        let next = self.next()?;
        if next.timeline() {
            return self.timeline_projection(&next).map(Some);
        }
        let past = &self.base.copies;
        let retained = next.count();
        Ok(Some(Projection {
            entries: past.layers.clone(),
            bytes: past.raw().map_or(0, str::len),
            next_count: retained,
            next_bytes: total(&next.entries),
            evicted: if self.mode == Mode::Update {
                past.layers.len() + 1 - retained
            } else {
                0
            },
            max_count: LIMIT,
            max_bytes: CAP,
            redo: None,
        }))
    }

    pub(super) fn archive(&self) -> Result<Option<Archive>> {
        if self.edition != Edition::Single {
            Ok(Some(self.next()?))
        } else if self.base.decision.tracked() {
            Err(denied())
        } else {
            Ok(None)
        }
    }

    pub(super) fn backup(&self) -> Result<Option<Zeroizing<String>>> {
        let Some(archive) = self.archive()? else {
            return Ok(
                (self.mode == Mode::Update).then(|| Zeroizing::new(self.base.note.body.clone()))
            );
        };
        if archive.timeline() {
            return self.timeline_backup(&archive);
        }
        let bytes = total(&archive.entries);
        if bytes == 0 {
            return Ok(None);
        }
        let mut body = Zeroizing::new(String::with_capacity(bytes));
        let prior = &self.base.copies;
        let start = if self.mode == Mode::Update {
            body.push_str(&self.base.note.body);
            0
        } else {
            prior.previous().ok_or_else(denied)?.len()
        };
        let n = bytes.checked_sub(body.len()).ok_or_else(denied)?;
        let older = prior.raw().unwrap_or("");
        body.push_str(older.get(start..start + n).ok_or_else(denied)?);
        if body.len() != bytes {
            return Err(denied());
        }
        Ok(Some(body))
    }
}
