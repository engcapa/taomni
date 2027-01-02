//! Separate bounded SHA-1 PACK/IDX v2 mixed same-pack OFS/REF graph.
//! Physical earlier OFS base may itself be an unresolved forward REF;
//! resolve the exact complete graph before choosing a typed closure. No
//! filesystem, Git lookup, original publication or owner authority here.
use super::*;
use delta_decode::{apply_delta, charge, inflate};
use ofs_index::{MAX_DEPTH, MAX_MEMBERS, distance};
use packed_index::{INDEX_BYTES, PACK_BYTES, indexed_rows, record_size, verify_decoded};

const BASE_BYTES: usize = 20;

// Preserve the precise encoding, not just a normalized base identifier.
// A backward positional edge is distinct from an original REF OID edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
enum Edge {
    Ofs {
        base: tree::Oid,
        offset: usize,
        back: usize,
    },
    Ref {
        base: tree::Oid,
    },
}

impl Edge {
    fn base(self) -> tree::Oid {
        match self {
            Self::Ofs { base, .. } | Self::Ref { base } => base,
        }
    }
}

#[derive(Clone, Copy)]
enum Encoding {
    Direct(Kind),
    Delta(Edge),
}

#[derive(Clone, Copy)]
struct Frame {
    offset: usize,
    end: usize,
    crc: u32,
    size: usize,
    header: usize,
    encoding: Encoding,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
struct Entry {
    offset: usize,
    end: usize,
    crc: u32,
    /// Direct decoded size or decoded delta instruction stream size.
    size: usize,
    header: usize,
    kind: Kind,
    depth: u8,
    edge: Option<Edge>,
}

impl Frame {
    fn resolve(self, kind: Kind, depth: u8, edge: Option<Edge>) -> Entry {
        Entry {
            offset: self.offset,
            end: self.end,
            crc: self.crc,
            size: self.size,
            header: self.header,
            kind,
            depth,
            edge,
        }
    }
}

fn direct_kind(typ: u8) -> Result<Kind> {
    match typ {
        1 => Ok(Kind::Commit),
        2 => Ok(Kind::Tree),
        3 => Ok(Kind::Blob),
        _ => Err(Issue::Unsupported),
    }
}

fn edge_ref(raw: &[u8], header: usize) -> Result<(tree::Oid, usize)> {
    let end = header.checked_add(BASE_BYTES).ok_or(Issue::Limit)?;
    let base: tree::Oid = raw
        .get(header..end)
        .ok_or(Issue::Identity)?
        .try_into()
        .map_err(|_| Issue::Identity)?;
    if base == [0; BASE_BYTES] {
        return Err(Issue::Identity);
    }
    Ok((base, end))
}

// Read and validate *every* indexed frame. OFS looks up a strict earlier
// indexed record start, never an arbitrary byte or a fallback OID search;
// type/depth are intentionally not assumed from prior physical ordering.
fn frames(
    pack: &[u8],
    index: &[u8],
    expected: &tree::Oid,
    check: &mut impl FnMut() -> bool,
) -> Result<BTreeMap<tree::Oid, Frame>> {
    if !check() {
        return Err(Issue::Interrupted);
    }
    let rows = indexed_rows(pack, index, expected, check)?;
    let end = pack.len() - 20;
    let mut offsets = BTreeMap::new();
    let mut all = BTreeMap::new();
    let mut saw_ofs = false;
    let mut saw_ref = false;
    for (i, &(offset, oid, crc)) in rows.iter().enumerate() {
        if !check() {
            return Err(Issue::Interrupted);
        }
        let next = rows.get(i + 1).map_or(end, |r| r.0);
        if next <= offset {
            return Err(Issue::Identity);
        }
        let raw = pack.get(offset..next).ok_or(Issue::Identity)?;
        if crc32fast::hash(raw) != crc {
            return Err(Issue::Identity);
        }
        let (size, mut header) = record_size(raw)?;
        let typ = (raw.first().ok_or(Issue::Identity)? >> 4) & 7;
        let encoding = match typ {
            1..=3 => Encoding::Direct(direct_kind(typ)?),
            6 => {
                let (back, used) = distance(raw.get(header..).ok_or(Issue::Identity)?, offset)?;
                header = header.checked_add(used).ok_or(Issue::Limit)?;
                let earlier = offset.checked_sub(back).ok_or(Issue::Identity)?;
                let base = *offsets.get(&earlier).ok_or(Issue::Identity)?;
                saw_ofs = true;
                Encoding::Delta(Edge::Ofs {
                    base,
                    offset: earlier,
                    back,
                })
            }
            7 => {
                let (base, used) = edge_ref(raw, header)?;
                if base == oid {
                    return Err(Issue::Identity);
                }
                header = used;
                saw_ref = true;
                Encoding::Delta(Edge::Ref { base })
            }
            // No tags, reserved encodings, thin/external resolution or
            // other object formats. Presence of an index alone is not proof.
            _ => return Err(Issue::Unsupported),
        };
        if header >= raw.len()
            || offsets.insert(offset, oid).is_some()
            || all
                .insert(
                    oid,
                    Frame {
                        offset,
                        end: next,
                        crc,
                        size,
                        header,
                        encoding,
                    },
                )
                .is_some()
        {
            return Err(Issue::Identity);
        }
    }
    if !check() {
        return Err(Issue::Interrupted);
    }
    if !saw_ofs || !saw_ref {
        return Err(Issue::Unsupported);
    }
    Ok(all)
}

// Mixed positional and OID edges form one exact DAG. Physical ordering
// is not topological: an earlier REF may await a later OFS, yielding a
// possible mixed cycle. Resolve all bounded frames iteratively; each node
// inherits the known direct root's type, with one total depth cap.
fn resolve(
    frames: &BTreeMap<tree::Oid, Frame>,
    check: &mut impl FnMut() -> bool,
) -> Result<BTreeMap<tree::Oid, Entry>> {
    let mut entries: BTreeMap<tree::Oid, Entry> = BTreeMap::new();
    for &id in frames.keys() {
        let mut path = Vec::with_capacity(usize::from(MAX_DEPTH));
        let mut current = id;
        loop {
            if !check() {
                return Err(Issue::Interrupted);
            }
            if entries.contains_key(&current) {
                break;
            }
            if path.contains(&current) {
                return Err(Issue::Identity);
            }
            let frame = *frames.get(&current).ok_or(Issue::Missing)?;
            match frame.encoding {
                Encoding::Direct(kind) => {
                    entries.insert(current, frame.resolve(kind, 0, None));
                    break;
                }
                Encoding::Delta(edge) => {
                    if path.len() >= usize::from(MAX_DEPTH) {
                        return Err(Issue::Limit);
                    }
                    path.push(current);
                    current = edge.base();
                }
            }
        }
        for child in path.into_iter().rev() {
            if !check() {
                return Err(Issue::Interrupted);
            }
            let frame = *frames.get(&child).ok_or(Issue::Identity)?;
            let Encoding::Delta(edge) = frame.encoding else {
                return Err(Issue::Identity);
            };
            let parent = entries.get(&edge.base()).ok_or(Issue::Identity)?;
            if let Edge::Ofs { offset, .. } = edge
                && parent.offset != offset
            {
                return Err(Issue::Identity);
            }
            let depth = parent
                .depth
                .checked_add(1)
                .filter(|d| *d <= MAX_DEPTH)
                .ok_or(Issue::Limit)?;
            if entries
                .insert(child, frame.resolve(parent.kind, depth, Some(edge)))
                .is_some()
            {
                return Err(Issue::Identity);
            }
        }
    }
    if !check() {
        return Err(Issue::Interrupted);
    }
    Ok(entries)
}

pub(super) struct Catalog {
    entries: BTreeMap<tree::Oid, Entry>,
    pack_oid: tree::Oid,
    index_sha256: String,
    pack_sha256: String,
}

impl Catalog {
    pub(super) fn parse(
        pack: &[u8],
        index: &[u8],
        expected: &tree::Oid,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Self> {
        let all = frames(pack, index, expected, check)?;
        let entries = resolve(&all, check)?;
        if !check() {
            return Err(Issue::Interrupted);
        }
        let index_sha256 = hex::encode(Sha256::digest(index));
        let pack_sha256 = hex::encode(Sha256::digest(pack));
        if !check() {
            return Err(Issue::Interrupted);
        }
        Ok(Self {
            entries,
            pack_oid: *expected,
            index_sha256,
            pack_sha256,
        })
    }

    pub(super) fn select(
        &self,
        kinds: &BTreeMap<tree::Oid, Kind>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Closure> {
        if kinds.is_empty() || kinds.len() > MAX_MEMBERS {
            return Err(Issue::Limit);
        }
        let mut members = BTreeMap::new();
        let mut declared = 0;
        let mut ofs = false;
        let mut refs = false;
        for (&oid, &kind) in kinds {
            let mut next = Some(oid);
            while let Some(id) = next {
                if !check() {
                    return Err(Issue::Interrupted);
                }
                let entry = *self.entries.get(&id).ok_or(Issue::Missing)?;
                if entry.kind != kind || entry.end - entry.offset - entry.header > WIRE as usize {
                    return Err(Issue::Unsupported);
                }
                match entry.edge {
                    Some(Edge::Ofs { .. }) => ofs = true,
                    Some(Edge::Ref { .. }) => refs = true,
                    None => {}
                }
                if members.insert(id, entry).is_none() {
                    charge(&mut declared, entry.size)?;
                    if members.len() > MAX_MEMBERS {
                        return Err(Issue::Limit);
                    }
                }
                next = entry.edge.map(Edge::base);
            }
        }
        // A pure/direct selected dependency subset of a mixed pack is
        // deliberately not evidence in this first narrow proof family.
        if !ofs || !refs {
            return Err(Issue::Unsupported);
        }
        let mut members = members
            .into_iter()
            .map(|(oid, entry)| Member { oid, entry })
            .collect::<Vec<_>>();
        members.sort_unstable_by_key(|v| (v.entry.depth, v.entry.offset, v.oid));
        if !check() {
            return Err(Issue::Interrupted);
        }
        Ok(Closure {
            selected: kinds.iter().map(|(&id, &kind)| (id, kind)).collect(),
            members,
            pack_oid: self.pack_oid,
            index_sha256: self.index_sha256.clone(),
            pack_sha256: self.pack_sha256.clone(),
        })
    }
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Member {
    oid: tree::Oid,
    entry: Entry,
}
#[derive(Debug, PartialEq, Eq, Serialize)]
pub(super) struct Closure {
    selected: Vec<(tree::Oid, Kind)>,
    members: Vec<Member>,
    pack_oid: tree::Oid,
    index_sha256: String,
    pack_sha256: String,
}

struct Decoded {
    offset: usize,
    kind: Kind,
    depth: u8,
    body: Zeroizing<Vec<u8>>,
}

// Independently check the exact original encoded edge before using a
// previously reconstructed base. Both forms must match their original
// header, normalized original base OID and physical positional evidence.
fn original_header(entry: &Entry, raw: &[u8]) -> Result<()> {
    let (size, header) = record_size(raw)?;
    if size != entry.size {
        return Err(Issue::Identity);
    }
    let typ = (raw.first().ok_or(Issue::Identity)? >> 4) & 7;
    let found = match entry.edge {
        None => {
            if entry.depth != 0 || direct_kind(typ)? != entry.kind {
                return Err(Issue::Identity);
            }
            header
        }
        Some(Edge::Ofs { offset, back, .. }) => {
            if typ != 6 {
                return Err(Issue::Identity);
            }
            let (actual, used) = distance(raw.get(header..).ok_or(Issue::Identity)?, entry.offset)?;
            if actual != back || entry.offset.checked_sub(actual) != Some(offset) {
                return Err(Issue::Identity);
            }
            header.checked_add(used).ok_or(Issue::Limit)?
        }
        Some(Edge::Ref { base }) => {
            if typ != 7 {
                return Err(Issue::Identity);
            }
            let (actual, end) = edge_ref(raw, header)?;
            if actual != base {
                return Err(Issue::Identity);
            }
            end
        }
    };
    if found != entry.header || found >= raw.len() {
        return Err(Issue::Identity);
    }
    Ok(())
}

impl Closure {
    pub(super) fn kinds(&self) -> BTreeMap<tree::Oid, Kind> {
        self.members.iter().map(|m| (m.oid, m.entry.kind)).collect()
    }
    pub(super) fn fingerprint(&self) -> Result<String> {
        hash(&("retained.conflict.mixed-closure.v1", self))
    }

    /// Bounded private verification on exactly the original pair and
    /// complete selected mixed closure. Never expose reconstructed bodies.
    pub(super) fn verify(
        &self,
        pack: &[u8],
        index: &[u8],
        check: &mut impl FnMut() -> bool,
    ) -> Result<()> {
        if pack.len() > PACK_BYTES || index.len() > INDEX_BYTES {
            return Err(Issue::Limit);
        }
        if !check() {
            return Err(Issue::Interrupted);
        }
        if hex::encode(Sha256::digest(pack)) != self.pack_sha256
            || hex::encode(Sha256::digest(index)) != self.index_sha256
        {
            return Err(Issue::Identity);
        }
        if !check() {
            return Err(Issue::Interrupted);
        }
        let mut decoded: BTreeMap<tree::Oid, Decoded> = BTreeMap::new();
        let mut budget = 0;
        for m in &self.members {
            if !check() {
                return Err(Issue::Interrupted);
            }
            let e = m.entry;
            let raw = pack.get(e.offset..e.end).ok_or(Issue::Identity)?;
            if crc32fast::hash(raw) != e.crc {
                return Err(Issue::Identity);
            }
            original_header(&e, raw)?;
            charge(&mut budget, e.size)?;
            let stream = inflate(raw.get(e.header..).ok_or(Issue::Identity)?, e.size, check)?;
            let body = match e.edge {
                None => stream,
                Some(edge) => {
                    let base = decoded.get(&edge.base()).ok_or(Issue::Identity)?;
                    if base.kind != e.kind
                        || base.depth.checked_add(1) != Some(e.depth)
                        || e.depth > MAX_DEPTH
                    {
                        return Err(Issue::Identity);
                    }
                    if let Edge::Ofs { offset, .. } = edge
                        && base.offset != offset
                    {
                        return Err(Issue::Identity);
                    }
                    apply_delta(&base.body, &stream, &mut budget, check)?
                }
            };
            verify_decoded(&body, &m.oid, e.kind)?;
            if decoded
                .insert(
                    m.oid,
                    Decoded {
                        offset: e.offset,
                        kind: e.kind,
                        depth: e.depth,
                        body,
                    },
                )
                .is_some()
            {
                return Err(Issue::Identity);
            }
        }
        if !check() {
            return Err(Issue::Interrupted);
        }
        if self
            .selected
            .iter()
            .any(|(id, kind)| decoded.get(id).is_none_or(|v| v.kind != *kind))
        {
            return Err(Issue::Identity);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "git_retained_mixed_index_tests.rs"]
pub(super) mod tests;
