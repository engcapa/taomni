//! Capture bounded compressed bytes of one unambiguous public conflict
//! group before and after publication. Decode a selected side only while
//! the exact witness, archive and an individual read decision are live.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "String")]
pub(in crate::orchestration) enum ConflictSide {
    Base,
    Ours,
    Theirs,
}

impl TryFrom<String> for ConflictSide {
    type Error = &'static str;

    fn try_from(raw: String) -> std::result::Result<Self, Self::Error> {
        match raw.as_str() {
            "base" => Ok(Self::Base),
            "ours" => Ok(Self::Ours),
            "theirs" => Ok(Self::Theirs),
            _ => Err("unknown conflict stage"),
        }
    }
}

impl ConflictSide {
    pub(in crate::orchestration) fn name(self) -> &'static str {
        match self {
            Self::Base => "base",
            Self::Ours => "ours",
            Self::Theirs => "theirs",
        }
    }
    fn index(self) -> usize {
        match self {
            Self::Base => 0,
            Self::Ours => 1,
            Self::Theirs => 2,
        }
    }
    pub(in super::super) fn bit(self) -> u8 {
        1 << self.index()
    }
}

// Only retained in memory while comparing both publication boundaries.
// The combined proof is bound into the original publication digest.
#[derive(Clone, PartialEq, Eq)]
pub(in super::super) struct Group {
    pub position: u16,
    pub mask: u8,
    pub compressed: String,
}

pub(in super::super) fn read_sides(
    index: &index::Unmerged,
    probe: &Probe,
    selected: Option<ConflictSide>,
    check: &mut impl FnMut() -> bool,
) -> Result<(Group, Option<Encoded>)> {
    let (_, sides, position) = index.public_sides()?;
    let mut mask = 0u8;
    let mut proofs = Vec::with_capacity(3);
    let mut chosen = None;
    for (i, object) in sides.into_iter().enumerate() {
        let Some(id) = object else { continue };
        let encoded = Encoded::read_at(probe, id, position, check)?;
        mask |= 1 << i;
        proofs.push(hash(&(
            "retained.conflict.wire.v1",
            position,
            i + 1,
            id,
            &encoded.site,
            hex::encode(Sha256::digest(&*encoded.bytes)),
        ))?);
        if selected.is_some_and(|side| side.index() == i) {
            chosen = Some(encoded);
        }
    }
    if selected.is_some() != chosen.is_some() || !matches!(mask, 3 | 5 | 6 | 7) || !check() {
        return Err(Issue::Identity);
    }
    let compressed = hash(&("retained.conflict.group.v1", position, mask, proofs))?;
    Ok((
        Group {
            position,
            mask,
            compressed,
        },
        chosen,
    ))
}

pub(in super::super) fn recover_side(
    index: &index::Unmerged,
    probe: &Probe,
    sample: &Sample,
    side: ConflictSide,
    encoded: Encoded,
    epoch: u64,
) -> Result<RecoveryBlob> {
    let (name, sides, position) = index.public_sides()?;
    if probe.locked
        || position != encoded.position
        || sides[side.index()] != Some(encoded.object)
        || sample.omitted != 0
        || sample.tree.is_none()
    {
        return Err(Issue::Identity);
    }
    // The confirmed disk copy is never a recovery target or a substitute
    // for a missing side. Do not duplicate a side already present on disk.
    let only_staged = match sample.blobs.get(name) {
        Some((0o100644, id)) if *id != encoded.object => false,
        None => true,
        _ => return Err(Issue::Unsupported),
    };
    let text = decode(&encoded.bytes, &encoded.object, epoch)?;
    let lower = Zeroizing::new(text.to_ascii_lowercase());
    if ["%pdf-", "%%eof", "data:", "-----begin", "javascript:"]
        .iter()
        .any(|v| lower.contains(*v))
        || text.starts_with("#!")
        || text.starts_with("MZ")
    {
        return Err(Issue::Unsupported);
    }
    let result = RecoveryBlob {
        text,
        only_staged,
        site: encoded.site,
        object: encoded.object,
    };
    result.recheck(probe)?;
    Ok(result)
}
