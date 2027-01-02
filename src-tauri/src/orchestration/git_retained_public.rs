//! Recover only a public loose object independently witnessed at both
//! boundaries of the original artifact publication. No object discovery,
//! packs, alternate stores, checkout writes or external programs.
use super::*;
use crate::orchestration::worktree_mgr::inputs::public::{LIMIT, public};
use flate2::{Decompress, FlushDecompress, Status};

const WIRE: u64 = 16 * 1024;
#[path = "git_retained_conflict_objects.rs"]
mod conflicts;
pub(super) use conflicts::Objects;
#[path = "git_retained_public_sides.rs"]
mod sides;
pub(in crate::orchestration) use sides::ConflictSide;
pub(super) use sides::{Group, read_sides, recover_side};

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct Original {
    position: u16,
    seal: String,
}

impl Original {
    pub(super) fn valid(&self) -> bool {
        self.position > 0
            && usize::from(self.position) <= MAX_ENTRIES
            && self.seal.len() == 64
            && self
                .seal
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            && self.seal.bytes().any(|b| b != b'0')
    }

    fn bind(&self, publication: &str) -> Result<Self> {
        Ok(Self {
            position: self.position,
            seal: hash(&("staged.public.published.v1", self, publication))?,
        })
    }
}

impl IndexWitness {
    fn same_index(&self, other: &Self) -> bool {
        self.format == other.format
            && self.conflicts == other.conflicts
            && self.site == other.site
            && self.image == other.image
            && self.semantic == other.semantic
    }

    // Never trade a valid v2/v3/v4 index witness for a changed object.
    // The additional opt-in recovery scope is all that can be lost.
    pub fn pair(&mut self, after: &Self, publication: Option<String>) -> bool {
        if self.conflicts.is_some() || after.conflicts.is_some() {
            return self.pair_conflicts(after, publication);
        }
        if !self.same_index(after) {
            return false;
        }
        self.recovery = self.recovery.as_ref().and_then(|prior| {
            if after.recovery.as_ref() != Some(prior) {
                return None;
            }
            prior.bind(publication.as_deref()?).ok()
        });
        true
    }

    pub fn recovery_slot(&self) -> Option<(u8, u16)> {
        if self.conflicts.is_some() {
            return None;
        }
        let record = self.recovery.as_ref()?;
        if !record.valid() {
            return None;
        }
        let format = match self.format {
            Some(Format::Dirc3) => 3,
            Some(Format::Dirc4) => 4,
            None => 2,
        };
        Some((format, record.position))
    }
}

type DirectoryId = (u64, u64, u32);

fn directory(dir: &File, device: u64) -> Result<DirectoryId> {
    let mark = stamp(dir, true)?;
    if mark.0 != device || mark.7 & 0o7022 != 0 {
        return Err(Issue::UnsafeEntry);
    }
    // Git can add an unrelated object or fan-out directory while
    // publishing the artifact. Bind ownership, identity and permissions.
    Ok((mark.0, mark.1, mark.7))
}

#[derive(Serialize, PartialEq, Eq)]
struct Location {
    objects: DirectoryId,
    fanout: DirectoryId,
    info: Option<DirectoryId>,
    file: Stamp,
    checkout: Stamp,
}

fn locate(probe: &Probe, oid: &tree::Oid) -> Result<(Location, File)> {
    let address = hex::encode(oid);
    let (fanout_name, member) = address.split_at(2);
    let device = stamp(&probe.common, true)?.0;
    let mut remaining = 4096usize;
    tree::exact_spelling(&probe.common, "objects", &mut remaining)?;
    let objects = subdir(&probe.common, "objects")?.ok_or(Issue::Missing)?;
    let object_id = directory(&objects, device)?;
    tree::exact_spelling(&objects, "info", &mut remaining)?;
    let info = match subdir(&objects, "info")? {
        Some(dir) => {
            for name in ["alternates", "http-alternates", "alternates.lock"] {
                tree::exact_spelling(&dir, name, &mut remaining)?;
                idle(&dir, name)?;
            }
            Some(directory(&dir, device)?)
        }
        None => None,
    };
    tree::exact_spelling(&objects, fanout_name, &mut remaining)?;
    let fanout = subdir(&objects, fanout_name)?.ok_or(Issue::Missing)?;
    let fanout_id = directory(&fanout, device)?;
    tree::exact_spelling(&fanout, member, &mut remaining)?;
    let mark = regular(&fanout, member)?.ok_or(Issue::Missing)?;
    let checkout = stamp(&probe.checkout, true)?;
    if checkout.7 & 0o7022 != 0
        || mark.0 != device
        || mark.7 & 0o7333 != 0
        || mark.7 & 0o400 == 0
        || !(1..=WIRE).contains(&mark.2)
    {
        return Err(Issue::UnsafeEntry);
    }
    let file = open_path(&fanout, Path::new(member), false).map_err(|_| Issue::Identity)?;
    if stamp(&file, false)? != mark {
        return Err(Issue::Identity);
    }
    Ok((
        Location {
            objects: object_id,
            fanout: fanout_id,
            info,
            file: mark,
            checkout,
        },
        file,
    ))
}

pub(super) struct Encoded {
    object: tree::Oid,
    position: u16,
    bytes: Zeroizing<Vec<u8>>,
    site: Location,
}

impl Encoded {
    fn read(index: &Index, probe: &Probe, check: &mut impl FnMut() -> bool) -> Result<Self> {
        let (_, object, position) = index.parsed.public_slot()?;
        Self::read_at(probe, object, position, check)
    }

    fn read_at(
        probe: &Probe,
        object: tree::Oid,
        position: u16,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Self> {
        if !check() {
            return Err(Issue::Interrupted);
        }
        let (site, mut file) = locate(probe, &object)?;
        let mut bytes = Zeroizing::new(vec![0; site.file.2 as usize]);
        file.read_exact(&mut bytes).map_err(|_| Issue::Identity)?;
        if !check()
            || file.read(&mut [0]).map_err(|_| Issue::Identity)? != 0
            || stamp(&file, false)? != site.file
            || locate(probe, &object)?.0 != site
        {
            return Err(Issue::Identity);
        }
        Ok(Self {
            object,
            position,
            bytes,
            site,
        })
    }

    fn proof(&self, index: &Index, inventory: &str) -> Result<Original> {
        Ok(Original {
            position: self.position,
            seal: hash(&(
                "staged.public.witness.v1",
                &index.seen.site,
                &index.seen.image,
                &index.seen.semantic,
                self.position,
                self.object,
                &self.site,
                inventory,
                hex::encode(Sha256::digest(&*self.bytes)),
            ))?,
        })
    }
}

fn decode(bytes: &[u8], oid: &tree::Oid, epoch: u64) -> Result<Zeroizing<String>> {
    let mut stream = Decompress::new(true);
    let mut output = Zeroizing::new(vec![0u8; LIMIT + 32]);
    let status = stream
        .decompress(bytes, &mut output, FlushDecompress::Finish)
        .map_err(|_| Issue::Unsupported)?;
    if status != Status::StreamEnd || stream.total_in() != bytes.len() as u64 {
        return Err(Issue::Unsupported);
    }
    let raw = output
        .get(..stream.total_out() as usize)
        .ok_or(Issue::Limit)?;
    let n = raw.iter().position(|b| *b == 0).ok_or(Issue::Unsupported)?;
    let body = &raw[n + 1..];
    if !(1..=LIMIT).contains(&body.len()) || &raw[..n] != format!("blob {}", body.len()).as_bytes()
    {
        return Err(Issue::Unsupported);
    }
    let mut digest = tree::blob(body.len() as u64);
    digest.update(body);
    if &digest.finalize()[..] != oid {
        return Err(Issue::Identity);
    }
    let text = std::str::from_utf8(body).map_err(|_| Issue::Unsupported)?;
    let folded = Zeroizing::new(text.to_ascii_lowercase());
    if !public(text, epoch)
        || text.contains(['/', '\\', '<', '>', '\r', '\t', '`'])
        || folded.contains(".public.txt")
        || folded.contains(".git")
        || text.chars().any(|c| c.is_control() && c != '\n')
    {
        return Err(Issue::UnsafeEntry);
    }
    Ok(Zeroizing::new(text.to_owned()))
}

pub(in crate::orchestration) struct RecoveryBlob {
    pub text: Zeroizing<String>,
    pub only_staged: bool,
    site: Location,
    object: tree::Oid,
}

impl RecoveryBlob {
    pub fn recheck(&self, probe: &Probe) -> Result<()> {
        if locate(probe, &self.object)?.0 != self.site {
            return Err(Issue::Identity);
        }
        Ok(())
    }
}

impl Index {
    // The publication pass records only a compressed-byte digest, the
    // immutable object location and bounded checkout metadata. It never
    // inflates an object or reads a checkout file's body.
    pub(super) fn capture_public(
        &self,
        probe: &Probe,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Original> {
        let encoded = Encoded::read(self, probe, check)?;
        let inventory = probe.inventory(check)?;
        if locate(probe, &encoded.object)?.0 != encoded.site {
            return Err(Issue::Identity);
        }
        encoded.proof(self, &inventory)
    }

    pub fn recover_public(
        &self,
        probe: &Probe,
        prior: &IndexWitness,
        publication: &str,
        sample: &Sample,
        epoch: u64,
        check: &mut impl FnMut() -> bool,
    ) -> Result<RecoveryBlob> {
        if !prior.same_index(&self.seen) || sample.omitted != 0 || probe.locked {
            return Err(Issue::Identity);
        }
        let original = prior.recovery.as_ref().ok_or(Issue::Unsupported)?;
        let (name, object, _) = self.parsed.public_slot()?;
        let only_staged = match sample.blobs.get(name) {
            Some((0o100644, id)) if *id != object => false,
            None => true,
            _ => return Err(Issue::Unsupported),
        };
        let encoded = Encoded::read(self, probe, check)?;
        let proof = encoded.proof(self, &sample.metadata)?.bind(publication)?;
        if proof != *original || !check() {
            return Err(Issue::Identity);
        }
        let text = decode(&encoded.bytes, &object, epoch)?;
        let result = RecoveryBlob {
            text,
            only_staged,
            site: encoded.site,
            object,
        };
        result.recheck(probe)?;
        Ok(result)
    }
}

#[cfg(test)]
pub(in crate::orchestration) use conflicts::mixed_test_pair;
