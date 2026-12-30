//! A separate, read-only conflict witness. It cannot serve as a tree,
//! stage-0 observation, export authority or clearance for removal.
use super::*;
use serde_json::{Value, json};
#[path = "git_retained_conflict_markers.rs"]
mod markers;
use markers::{Mode, State};

pub(super) const DOMAIN: &str = "retained.conflict.site.v1";

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Origin {
    records: usize,
    groups: usize,
    blobs: usize,
    mode: Mode,
    publication: Option<String>,
}

impl Origin {
    pub(super) fn attach(&mut self, value: Option<String>) -> bool {
        if self.publication.is_some() {
            return false;
        }
        self.publication = value;
        self.valid()
    }

    pub(super) fn valid(&self) -> bool {
        (2..=MAX_ENTRIES).contains(&self.records)
            && (1..=self.records / 2).contains(&self.groups)
            && (1..=self.records).contains(&self.blobs)
            && self.blobs <= 3 * self.groups
            && self.publication.as_ref().is_some_and(|d| {
                d.len() == 64
                    && d.bytes()
                        .all(|v| v.is_ascii_hexdigit() && !v.is_ascii_uppercase())
                    && d.bytes().any(|v| v != b'0')
            })
    }
}

impl IndexWitness {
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
        Some(
            json!({"format":format,"records":origin.records,"groups":origin.groups,
            "blobs":origin.blobs,"mode":origin.mode}),
        )
    }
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
    fn read(probe: &Probe, anchor: &Anchor<'_>, check: &mut impl FnMut() -> bool) -> Result<Self> {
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
        let objects = public::Objects::capture(probe, &ids, &markers.commits, markers.auto, check)?;
        let inventory = probe.inventory(check)?;
        let site = hash(&(DOMAIN, anchor))?;
        let proof = IndexWitness {
            site,
            image: hash(&(
                "retained.conflict.image.v1",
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
                publication: None,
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
        result.stable(probe)?;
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

    fn bound(&self, prior: &IndexWitness, published: String) -> Result<()> {
        let mut current = self.proof.clone();
        let origin = current.conflicts.as_mut().ok_or(Issue::Identity)?;
        if !origin.attach(Some(published)) || current != *prior {
            return Err(Issue::Identity);
        }
        Ok(())
    }
}

// The before and after images contain only the stamps of named loose
// objects. They never inflate object data or read checkout file payloads.
pub(super) fn capture(
    anchor: &Anchor<'_>,
    probe: &Probe,
    check: &mut impl FnMut() -> bool,
    publication: Option<(&str, &str)>,
) -> Result<(IndexWitness, Option<String>)> {
    let image = Image::read(probe, anchor, check)?;
    let published = publication
        .map(|(name, tree)| probe.artifact(name, tree))
        .transpose()?;
    let current = anchor.verify(check)?;
    if current.stamp != probe.stamp || current.inventory(check)? != image.inventory {
        return Err(Issue::Identity);
    }
    image.stable(&current)?;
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
    pub fn recheck(&self, probe: &Probe) -> Result<()> {
        self.sample.recheck(probe)?;
        self.image.stable(probe)
    }
}

impl Probe {
    pub fn verify_conflicts(
        &self,
        anchor: &Anchor<'_>,
        prior: &IndexWitness,
        reference: &str,
        tree: &str,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Verified> {
        if !prior.conflicted() || !prior.valid(anchor)? {
            return Err(Issue::Identity);
        }
        let first = Image::read(self, anchor, check)?;
        first.bound(prior, self.artifact(reference, tree)?)?;
        // Only after the complete original publication and both capture
        // boundaries agree can we inspect a single compressed payload.
        first.objects.verify(self, check)?;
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
        let last = Image::read(&current, anchor, check)?;
        last.bound(prior, current.artifact(reference, tree)?)?;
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
