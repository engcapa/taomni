//! The redo track is present only for explicit v3 decisions. Its first
//! entry is the only permitted forward step. Neither list carries text.
use super::*;

pub(super) fn future(decision: &Decision) -> &[Entry] {
    match decision {
        Decision::Revision(r) => r.history.as_ref().map_or(&[] as &[Entry], Archive::later),
        Decision::Original(_) => &[],
    }
}

pub(super) fn advance(
    previous: &Decision,
    mode: Mode,
    updated: i64,
    bytes: usize,
    legacy: Option<u16>,
) -> Result<Archive> {
    let mut entries = original(previous, legacy)?;
    let mut later = future(previous).to_vec();
    let current = Entry {
        version: previous.id().to_owned(),
        updated,
        bytes: bounds(bytes)?,
    };
    match mode {
        Mode::Update => {
            // Editing an earlier version creates a new branch. There is
            // no path back to a discarded forward entry via its old ID.
            entries.insert(0, current);
            later.clear();
        }
        Mode::Undo => {
            if entries.is_empty() {
                return Err(denied());
            }
            entries.remove(0);
            later.insert(0, current);
        }
        Mode::Redo => {
            if later.is_empty() {
                return Err(denied());
            }
            later.remove(0);
            entries.insert(0, current);
        }
    }
    // Both directions share one private Notes column and four slots.
    // Always retain the inverse of this operation. Prefer preserving
    // further steps in the chosen direction over its farthest inverse.
    while entries.len() + later.len() > LIMIT || total(&entries) + total(&later) > CAP {
        let (inverse, continuation) = if mode == Mode::Undo {
            (&mut later, &mut entries)
        } else {
            (&mut entries, &mut later)
        };
        if inverse.len() > 1 {
            inverse.pop();
        } else {
            continuation.pop().ok_or_else(denied)?;
        }
    }
    let archive = Archive {
        entries,
        future: Some(later),
        inherited_bytes: legacy,
    };
    archive.validate()?;
    Ok(archive)
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Forward {
    #[serde(deserialize_with = "limited")]
    entries: Vec<Layer>,
    bytes: usize,
    next_count: usize,
    next_bytes: usize,
    evicted: usize,
}

fn size(layers: &[Layer]) -> usize {
    layers.iter().map(|v| usize::from(v.bytes)).sum()
}

// Selecting an already retained body creates a fresh update preview.
// It never advances an undo/redo cursor and never looks up an arbitrary
// receipt. The direction, ordinal and complete public layer must agree.
#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Side {
    Undo,
    Redo,
}

#[derive(Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in super::super::super) struct Selection {
    side: Side,
    index: u8,
    entry: Layer,
}

impl Copies {
    pub(in super::super) fn selected(&self, choice: &Selection) -> Result<Zeroizing<String>> {
        let (entries, offset) = match choice.side {
            Side::Undo => (&self.layers, 0),
            Side::Redo => (&self.future, size(&self.layers)),
        };
        let index = usize::from(choice.index);
        if entries.get(index) != Some(&choice.entry) {
            return Err(denied());
        }
        let start = offset + size(&entries[..index]);
        let end = start + usize::from(choice.entry.bytes);
        self.raw()
            .and_then(|body| body.get(start..end))
            .map(|text| Zeroizing::new(text.to_owned()))
            .ok_or_else(denied)
    }

    pub(in super::super) fn following(&self) -> Option<&str> {
        let start = size(&self.layers);
        self.raw()?
            .get(start..start + usize::from(self.future.first()?.bytes))
    }
    fn body(&self, entry: &Entry) -> Result<&str> {
        let text = self.raw().ok_or_else(denied)?;
        let mut offset = 0usize;
        for layer in self.layers.iter().chain(&self.future) {
            let end = offset
                .checked_add(usize::from(layer.bytes))
                .ok_or_else(denied)?;
            if layer.version_id == entry.version && layer.bytes == entry.bytes {
                return text.get(offset..end).ok_or_else(denied);
            }
            offset = end;
        }
        Err(denied())
    }
}

impl Pending {
    pub(super) fn timeline_projection(&self, next: &Archive) -> Result<Projection> {
        let copies = &self.base.copies;
        let older = if self.mode == Mode::Undo {
            copies.layers.len().checked_sub(1).ok_or_else(denied)?
        } else {
            copies.layers.len() + 1
        };
        let newer = match self.mode {
            Mode::Update => copies.future.len(),
            Mode::Undo => copies.future.len() + 1,
            Mode::Redo => copies.future.len().checked_sub(1).ok_or_else(denied)?,
        };
        Ok(Projection {
            entries: copies.layers.clone(),
            bytes: size(&copies.layers),
            next_count: next.count(),
            next_bytes: total(&next.entries),
            evicted: older.checked_sub(next.count()).ok_or_else(denied)?,
            max_count: LIMIT,
            max_bytes: CAP,
            redo: Some(Forward {
                entries: copies.future.clone(),
                bytes: size(&copies.future),
                next_count: next.redo_count(),
                next_bytes: total(next.later()),
                evicted: newer.checked_sub(next.redo_count()).ok_or_else(denied)?,
            }),
        })
    }

    pub(super) fn timeline_backup(&self, next: &Archive) -> Result<Option<Zeroizing<String>>> {
        let bytes = total(&next.entries) + total(next.later());
        if !(1..=CAP).contains(&bytes) {
            return Err(denied());
        }
        let mut raw = Zeroizing::new(String::with_capacity(bytes));
        for entry in next.entries.iter().chain(next.later()) {
            let layer = if entry.version == self.base.decision.id() {
                self.base.note.body.as_str()
            } else {
                self.base.copies.body(entry)?
            };
            if layer.len() != usize::from(entry.bytes) {
                return Err(denied());
            }
            raw.push_str(layer);
        }
        if raw.len() != bytes {
            return Err(denied());
        }
        Ok(Some(raw))
    }
}
