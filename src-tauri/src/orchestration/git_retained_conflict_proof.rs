//! A separate, read-only conflict witness. It cannot serve as a tree,
//! stage-0 observation, export authority or clearance for removal.
use super::*;
use serde_json::{Value, json};
#[path = "git_retained_conflict_markers.rs"]
mod markers;
use markers::{Mode, State};

// Keep marker parsing, object checks and the durable review under one bound.
pub(super) const MAX_INCOMING: usize = 8;
pub(super) const DOMAIN: &str = "retained.conflict.site.v1";
pub(super) const REF_DOMAIN: &str = "retained.conflict.ref.site.v1";
pub(super) const MIXED_DOMAIN: &str = "retained.conflict.mixed.site.v1";

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Origin {
    records: usize,
    groups: usize,
    blobs: usize,
    mode: Mode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    heads: Option<usize>,
    publication: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    packed: bool,
    // An OFS-origin is never a direct-pack origin. Omit the new field
    // for every historical loose or direct witness.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    ofs: bool,
    // REF is an exclusive compact representation, not packed+ref flags.
    // Keep the worst valid DIRC4 multi-merge envelope under 512 bytes,
    // and every historical loose/direct/OFS serialized byte unchanged.
    #[serde(rename = "ref", default, skip_serializing_if = "std::ops::Not::not")]
    ref_delta: bool,
    // Independent exclusive mixed provenance. Omit it from every older
    // witness; "mixed":true fits the same bounded canonical envelope.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    mixed: bool,
    // Keep the original 512-byte canonical settings limit. The two numbers
    // are the redacted path position and the presence mask for stages 1..3.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sides: Option<(u16, u8)>,
    #[serde(skip)]
    pending: Option<public::Group>,
}

fn digest_value(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|v| v.is_ascii_hexdigit() && !v.is_ascii_uppercase())
        && value.bytes().any(|v| v != b'0')
}

impl Origin {
    pub(super) fn ref_delta(&self) -> bool {
        self.ref_delta
    }

    pub(super) fn mixed(&self) -> bool {
        self.mixed
    }

    fn packed(&self) -> bool {
        self.packed || self.ref_delta || self.mixed
    }

    fn attach(&mut self, value: Option<String>) -> bool {
        let Some(raw) = value.filter(|v| digest_value(v)) else {
            return false;
        };
        if self.publication.is_some() || self.sides.is_some() {
            return false;
        }
        self.publication = if let Some(group) = self.pending.take() {
            self.sides = Some((group.position, group.mask));
            hash(&(
                "retained.conflict.public.v1",
                raw,
                self.sides,
                group.compressed,
            ))
            .ok()
        } else {
            Some(raw)
        };
        self.valid()
    }

    pub(super) fn valid(&self) -> bool {
        let complete = match self.heads {
            Some(n) => self.mode.multiple() && (2..=MAX_INCOMING).contains(&n),
            None => !self.mode.multiple(),
        };
        complete
            && (2..=MAX_ENTRIES).contains(&self.records)
            && (1..=self.records / 2).contains(&self.groups)
            && (1..=self.records).contains(&self.blobs)
            && self.blobs <= 3 * self.groups
            && self.pending.is_none()
            && (!self.ofs || self.packed)
            && (!self.ref_delta || (!self.packed && !self.ofs && !self.mixed))
            && (!self.mixed || (!self.packed && !self.ofs && !self.ref_delta))
            && (!self.packed() || self.sides.is_none())
            && self.sides.is_none_or(|(position, mask)| {
                matches!(mask, 3 | 5 | 6 | 7)
                    && usize::from(position) > 0
                    && usize::from(position) <= self.records - self.groups
                    && mask.count_ones() as usize <= self.blobs
            })
            && self.publication.as_deref().is_some_and(digest_value)
    }
}

impl IndexWitness {
    pub(super) fn pair_conflicts(&mut self, after: &Self, publication: Option<String>) -> bool {
        if self.recovery.is_some() || after.recovery.is_some() {
            return false;
        }
        let mut other = after.clone();
        let (Some(left), Some(right)) = (self.conflicts.as_mut(), other.conflicts.as_mut()) else {
            return false;
        };
        let old = left.pending.take();
        let new = right.pending.take();
        if *self != other {
            return false;
        }
        let Some(origin) = self.conflicts.as_mut() else {
            return false;
        };
        // A missing or unpaired optional witness can only keep the older
        // read-only comparison. Never synthesize it from a later checkout.
        origin.pending = old.filter(|value| Some(value) == new.as_ref());
        origin.attach(publication)
    }

    pub fn conflict_slot(&self, side: ConflictSide) -> Option<(u8, u16)> {
        let origin = self.conflicts.as_ref()?;
        let (position, mask) = origin.sides?;
        if !origin.valid() || self.recovery.is_some() || mask & side.bit() == 0 {
            return None;
        }
        let format = match self.format {
            None => 2,
            Some(Format::Dirc3) => 3,
            Some(Format::Dirc4) => 4,
        };
        Some((format, position))
    }

    pub fn packed_conflicts(&self) -> bool {
        self.conflicts.as_ref().is_some_and(Origin::packed)
    }

    pub fn ofs_conflicts(&self) -> bool {
        self.conflicts.as_ref().is_some_and(|v| v.ofs)
    }
    pub fn ref_conflicts(&self) -> bool {
        self.conflicts.as_ref().is_some_and(Origin::ref_delta)
    }
    // A location observed at one boundary is not a published receipt.
    // Only the original matching pair can attach the publication digest.
    pub fn mixed_conflicts(&self) -> bool {
        self.conflicts.as_ref().is_some_and(Origin::mixed)
    }

    pub fn mixed_receipt_ready(&self) -> bool {
        self.recovery.is_none()
            && self
                .conflicts
                .as_ref()
                .is_some_and(|v| v.mixed() && v.valid())
    }

    pub fn ref_receipt_ready(&self) -> bool {
        self.recovery.is_none()
            && self
                .conflicts
                .as_ref()
                .is_some_and(|v| v.ref_delta() && v.valid())
    }

    pub fn conflicted(&self) -> bool {
        self.conflicts.is_some()
    }

    pub fn conflict_scope(&self) -> Option<Value> {
        let origin = self.conflicts.as_ref()?;
        let format = match self.format {
            None => 2,
            Some(Format::Dirc3) => 3,
            Some(Format::Dirc4) => 4,
        };
        let mut scope = json!({"format":format,"records":origin.records,"groups":origin.groups,
            "blobs":origin.blobs,"mode":origin.mode});
        if let Some(count) = origin.heads {
            scope["heads"] = json!(count);
        }
        if origin.mixed {
            scope["storage"] = json!("packedMixed");
        } else if origin.ref_delta {
            scope["storage"] = json!("packedRef");
        } else if origin.ofs {
            scope["storage"] = json!("packedOfs");
        } else if origin.packed {
            scope["storage"] = json!("packed");
        }
        Some(scope)
    }
}

#[derive(Clone, Copy)]
enum ReadPurpose {
    OriginalPublication,
    Existing,
    RefOnly,
}

struct Image {
    proof: IndexWitness,
    index: Stamp,
    markers: State,
    files: index::Unmerged,
    objects: public::Objects,
    inventory: String,
}

impl Image {
    fn read(
        probe: &Probe,
        anchor: &Anchor<'_>,
        purpose: ReadPurpose,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Self> {
        let markers = State::read(probe, anchor, check)?;
        let index = index_stamp(probe)?;
        let data = probe.image_bytes(index, check, index_stamp)?;
        let files = index::Unmerged::parse(&data, check)?;
        let format = match files.format {
            2 => None,
            3 => Some(Format::Dirc3),
            4 => Some(Format::Dirc4),
            _ => return Err(Issue::Unsupported),
        };
        let ids = files.objects();
        let objects = match purpose {
            ReadPurpose::OriginalPublication => public::Objects::capture_publication(
                probe,
                anchor,
                &ids,
                &markers.commits,
                markers.auto,
                check,
            )?,
            ReadPurpose::Existing => {
                public::Objects::capture(probe, &ids, &markers.commits, markers.auto, check)?
            }
            ReadPurpose::RefOnly => {
                public::Objects::capture_ref(probe, &ids, &markers.commits, markers.auto, check)?
            }
        };
        let inventory = probe.inventory(check)?;
        // A marker removal or substitution is not an old provenance.
        // Both site and image use distinct REF and mixed domains.
        let (site_domain, image_domain) = if objects.mixed() {
            (MIXED_DOMAIN, "retained.conflict.mixed.image.v1")
        } else if objects.ref_delta() {
            (REF_DOMAIN, "retained.conflict.ref.image.v1")
        } else {
            (DOMAIN, "retained.conflict.image.v1")
        };
        let site = hash(&(site_domain, anchor))?;
        let proof = IndexWitness {
            site,
            image: hash(&(
                image_domain,
                &probe.stamp,
                index,
                hex::encode(Sha256::digest(&*data)),
                &markers,
                objects.fingerprint()?,
                &inventory,
            ))?,
            semantic: files.semantic()?,
            format,
            recovery: None,
            conflicts: Some(Origin {
                records: files.records,
                groups: files.groups,
                blobs: ids.len(),
                mode: markers.mode,
                heads: markers.mode.multiple().then(|| markers.commits.len() - 1),
                publication: None,
                packed: objects.packed() && !objects.ref_delta() && !objects.mixed(),
                ofs: objects.ofs(),
                ref_delta: objects.ref_delta(),
                mixed: objects.mixed(),
                sides: None,
                pending: None,
            }),
        };
        let result = Self {
            proof,
            index,
            markers,
            files,
            objects,
            inventory,
        };
        if matches!(purpose, ReadPurpose::OriginalPublication) {
            result.stable_publication(probe, anchor, check)?;
        } else {
            result.stable(probe)?;
        }
        Ok(result)
    }

    fn stable(&self, probe: &Probe) -> Result<()> {
        self.markers.recheck(probe)?;
        self.objects.recheck(probe)?;
        if index_stamp(probe)? != self.index {
            return Err(Issue::Identity);
        }
        self.markers.recheck(probe)
    }

    // Only the fresh original publication can recheck a mixed location.
    // Existing conflict compare/recovery routes still use stable() and
    // the old generic descriptor reader, which fails closed for mixed.
    fn stable_publication(
        &self,
        probe: &Probe,
        anchor: &Anchor<'_>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<()> {
        if !self.objects.mixed() {
            return self.stable(probe);
        }
        self.markers.recheck(probe)?;
        self.objects.recheck_publication(probe, anchor, check)?;
        if index_stamp(probe)? != self.index {
            return Err(Issue::Identity);
        }
        self.markers.recheck(probe)
    }

    fn bound(
        &self,
        probe: &Probe,
        prior: &IndexWitness,
        published: String,
        selected: Option<ConflictSide>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Option<public::Encoded>> {
        let mut expected = prior.clone();
        let prior_origin = expected.conflicts.as_mut().ok_or(Issue::Identity)?;
        let extended = prior_origin.sides.take().is_some();
        prior_origin.publication = None;
        if expected != self.proof || (!extended && selected.is_some()) {
            return Err(Issue::Identity);
        }
        let mut current = self.proof.clone();
        let origin = current.conflicts.as_mut().ok_or(Issue::Identity)?;
        let mut bytes = None;
        if extended {
            let (group, chosen) = public::read_sides(&self.files, probe, selected, check)?;
            origin.pending = Some(group);
            bytes = chosen;
        }
        if !origin.attach(Some(published)) || current != *prior {
            return Err(Issue::Identity);
        }
        Ok(bytes)
    }
}

// A single eligible *.public.txt conflict may add compressed-byte evidence.
// Neither publication boundary inflates a blob or reads checkout file text.
pub(super) fn capture(
    anchor: &Anchor<'_>,
    probe: &Probe,
    check: &mut impl FnMut() -> bool,
    publication: Option<(&str, &str)>,
) -> Result<(IndexWitness, Option<String>)> {
    let mut image = Image::read(probe, anchor, ReadPurpose::OriginalPublication, check)?;
    if let Some(origin) = &mut image.proof.conflicts
        && !origin.packed()
    {
        origin.pending = match public::read_sides(&image.files, probe, None, check) {
            Ok((group, None)) => Some(group),
            Err(Issue::Interrupted) => return Err(Issue::Interrupted),
            _ => None,
        };
    }
    let published = publication
        .map(|(name, tree)| probe.artifact(name, tree))
        .transpose()?;
    let current = anchor.verify(check)?;
    if current.stamp != probe.stamp || current.inventory(check)? != image.inventory {
        return Err(Issue::Identity);
    }
    image.stable_publication(&current, anchor, check)?;
    if !check() {
        return Err(Issue::Interrupted);
    }
    Ok((image.proof, published))
}

pub(in crate::orchestration) struct Verified {
    pub sample: Sample,
    pub details: Value,
    image: Image,
}

impl Verified {
    pub fn recover_side(
        &self,
        probe: &Probe,
        prior: &IndexWitness,
        publication: &str,
        side: ConflictSide,
        epoch: u64,
        check: &mut impl FnMut() -> bool,
    ) -> Result<RecoveryBlob> {
        if probe.locked
            || prior.packed_conflicts()
            || self.image.objects.packed()
            || prior.conflict_slot(side).is_none()
            || !check()
        {
            return Err(Issue::Identity);
        }
        self.recheck(probe)?;
        // Seal and decode the very same buffer. The other, unselected
        // stages must still match both publication boundaries too.
        let encoded = self
            .image
            .bound(probe, prior, publication.to_owned(), Some(side), check)?
            .ok_or(Issue::Identity)?;
        let value =
            public::recover_side(&self.image.files, probe, &self.sample, side, encoded, epoch)?;
        if !check() {
            return Err(Issue::Interrupted);
        }
        self.recheck(probe)?;
        Ok(value)
    }

    pub fn recheck(&self, probe: &Probe) -> Result<()> {
        self.sample.recheck(probe)?;
        self.image.stable(probe)
    }
}

#[derive(Clone, Copy)]
enum StorageMode {
    Loose,
    DirectPacked,
    OfsPacked,
    RefPacked,
}
impl StorageMode {
    fn matches(self, packed: bool, ofs: bool, ref_delta: bool, mixed: bool) -> bool {
        !mixed
            && matches!(
                (self, packed, ofs, ref_delta),
                (Self::Loose, false, false, false)
                    | (Self::DirectPacked, true, false, false)
                    | (Self::OfsPacked, true, true, false)
                    | (Self::RefPacked, true, false, true)
            )
    }
    fn purpose(self) -> ReadPurpose {
        match self {
            Self::RefPacked => ReadPurpose::RefOnly,
            _ => ReadPurpose::Existing,
        }
    }
}

/// Location-only original proof, never a decoded comparison receipt.
pub(in crate::orchestration) struct CheckedOfsOrigin(Image);

impl CheckedOfsOrigin {
    pub fn recheck(&self, probe: &Probe) -> Result<()> {
        self.0.stable(probe)
    }
}

/// Explicit original REF location only, not a decoded comparison receipt.
pub(in crate::orchestration) struct CheckedRefOrigin(Image);
impl CheckedRefOrigin {
    pub fn recheck(&self, probe: &Probe) -> Result<()> {
        self.0.stable(probe)
    }
}

impl Probe {
    pub fn inspect_ref_origin(
        &self,
        anchor: &Anchor<'_>,
        prior: &IndexWitness,
        reference: &str,
        tree: &str,
        check: &mut impl FnMut() -> bool,
    ) -> Result<CheckedRefOrigin> {
        if !prior.ref_receipt_ready()
            || !StorageMode::RefPacked.matches(
                prior.packed_conflicts(),
                prior.ofs_conflicts(),
                prior.ref_conflicts(),
                prior.mixed_conflicts(),
            )
            || !prior.valid(anchor)?
        {
            return Err(Issue::Identity);
        }
        let first = Image::read(self, anchor, ReadPurpose::RefOnly, check)?;
        if !first.objects.ref_delta() {
            return Err(Issue::Identity);
        }
        // Scope only: bind original immutable location/publication; never
        // decode any private REF object before positive owner consent.
        drop(first.bound(self, prior, self.artifact(reference, tree)?, None, check)?);
        let current = anchor.verify(check)?;
        if current.stamp != self.stamp || current.inventory(check)? != first.inventory {
            return Err(Issue::Identity);
        }
        first.stable(&current)?;
        if !check() {
            return Err(Issue::Interrupted);
        }
        Ok(CheckedRefOrigin(first))
    }

    /// A new OFS inspection must itself bind the original publication
    /// and complete location closure. Do not inflate or read stage text
    /// until a separately confirmed, single-use comparison.
    pub fn inspect_ofs_origin(
        &self,
        anchor: &Anchor<'_>,
        prior: &IndexWitness,
        reference: &str,
        tree: &str,
        check: &mut impl FnMut() -> bool,
    ) -> Result<CheckedOfsOrigin> {
        if !prior.conflicted()
            || !StorageMode::OfsPacked.matches(
                prior.packed_conflicts(),
                prior.ofs_conflicts(),
                prior.ref_conflicts(),
                prior.mixed_conflicts(),
            )
            || !prior.valid(anchor)?
        {
            return Err(Issue::Identity);
        }
        let first = Image::read(self, anchor, ReadPurpose::Existing, check)?;
        if !first.objects.ofs() {
            return Err(Issue::Identity);
        }
        drop(first.bound(self, prior, self.artifact(reference, tree)?, None, check)?);
        let current = anchor.verify(check)?;
        if current.stamp != self.stamp || current.inventory(check)? != first.inventory {
            return Err(Issue::Identity);
        }
        first.stable(&current)?;
        if !check() {
            return Err(Issue::Interrupted);
        }
        Ok(CheckedOfsOrigin(first))
    }

    pub fn verify_conflicts(
        &self,
        anchor: &Anchor<'_>,
        prior: &IndexWitness,
        reference: &str,
        tree: &str,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Verified> {
        self.verify_conflict_storage(anchor, prior, reference, tree, StorageMode::Loose, check)
    }

    /// Separate packed-only observation. Callers must independently admit
    /// and consume the specifically packed owner review.
    pub fn verify_packed_conflicts(
        &self,
        anchor: &Anchor<'_>,
        prior: &IndexWitness,
        reference: &str,
        tree: &str,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Verified> {
        self.verify_conflict_storage(
            anchor,
            prior,
            reference,
            tree,
            StorageMode::DirectPacked,
            check,
        )
    }

    // Separate original OFS-only observation. Callers must admit
    // and consume its distinct owner review. No capability is advertised.
    pub fn verify_ofs_conflicts(
        &self,
        anchor: &Anchor<'_>,
        prior: &IndexWitness,
        reference: &str,
        tree: &str,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Verified> {
        self.verify_conflict_storage(
            anchor,
            prior,
            reference,
            tree,
            StorageMode::OfsPacked,
            check,
        )
    }

    // Called solely by the explicit REF owner comparison after separately
    // consuming its original exact positive review. No copy/restore right.
    pub fn verify_ref_conflicts(
        &self,
        anchor: &Anchor<'_>,
        prior: &IndexWitness,
        reference: &str,
        tree: &str,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Verified> {
        if !prior.ref_receipt_ready() {
            return Err(Issue::Identity);
        }
        self.verify_conflict_storage(
            anchor,
            prior,
            reference,
            tree,
            StorageMode::RefPacked,
            check,
        )
    }

    fn verify_conflict_storage(
        &self,
        anchor: &Anchor<'_>,
        prior: &IndexWitness,
        reference: &str,
        tree: &str,
        storage: StorageMode,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Verified> {
        if !storage.matches(
            prior.packed_conflicts(),
            prior.ofs_conflicts(),
            prior.ref_conflicts(),
            prior.mixed_conflicts(),
        ) || !prior.conflicted()
            || !prior.valid(anchor)?
        {
            return Err(Issue::Identity);
        }
        let first = Image::read(self, anchor, storage.purpose(), check)?;
        if !storage.matches(
            first.objects.packed(),
            first.objects.ofs(),
            first.objects.ref_delta(),
            first.objects.mixed(),
        ) {
            return Err(Issue::Identity);
        }
        drop(first.bound(self, prior, self.artifact(reference, tree)?, None, check)?);
        // Only after the complete original publication and both capture
        // boundaries agree can we inflate even one object.
        match storage {
            StorageMode::RefPacked => first.objects.verify_ref(self, check)?,
            _ => first.objects.verify(self, check)?,
        }
        let sample = self.sample_tree(anchor.head, check)?;
        if sample.metadata != first.inventory
            || sample.omitted != 0
            || sample.tree.as_deref() != Some(tree)
            || sample.files != sample.blobs.len()
        {
            return Err(Issue::Identity);
        }
        let current = anchor.verify(check)?;
        if current.stamp != self.stamp {
            return Err(Issue::Identity);
        }
        let last = Image::read(&current, anchor, storage.purpose(), check)?;
        if !storage.matches(
            last.objects.packed(),
            last.objects.ofs(),
            last.objects.ref_delta(),
            last.objects.mixed(),
        ) {
            return Err(Issue::Identity);
        }
        drop(last.bound(
            &current,
            prior,
            current.artifact(reference, tree)?,
            None,
            check,
        )?);
        first.stable(&current)?;
        sample.stable_check(&current, check)?;
        let details = last.files.details(&sample.blobs)?;
        if !check() {
            return Err(Issue::Interrupted);
        }
        Ok(Verified {
            image: last,
            sample,
            details,
        })
    }
}
