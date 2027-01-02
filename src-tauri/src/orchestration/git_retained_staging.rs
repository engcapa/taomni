//! Inspect the original linked checkout's own index through held
//! descriptors. No repository discovery, command or object lookup here.
use super::*;
use serde::Deserialize;
use std::io::Read;
use zeroize::Zeroizing;
#[path = "git_retained_conflict_proof.rs"]
mod conflicts;
#[path = "git_retained_public.rs"]
mod public;
pub(in crate::orchestration) use conflicts::{
    CheckedOfsOrigin, CheckedRefOrigin, Verified as VerifiedConflicts,
};
pub(in crate::orchestration) use public::{ConflictSide, RecoveryBlob};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
enum Format {
    #[serde(rename = "dirc3")]
    Dirc3,
    #[serde(rename = "dirc4")]
    Dirc4,
}

#[derive(Clone, Copy)]
enum Purpose {
    Publication,
    Original,
    Extended,
    Compressed,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::orchestration) struct IndexWitness {
    site: String,
    image: String,
    semantic: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    format: Option<Format>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recovery: Option<public::Original>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    conflicts: Option<conflicts::Origin>,
}

pub(in crate::orchestration) struct Index {
    stamp: Stamp,
    seen: IndexWitness,
    parsed: index::Parsed,
}

fn private_parents(probe: &Probe) -> Result<()> {
    for dir in [&probe.common, &probe.worktrees, &probe.local] {
        if stamp(dir, true)?.7 & 0o022 != 0 {
            return Err(Issue::UnsafeEntry);
        }
    }
    Ok(())
}

fn check_directory(probe: &Probe) -> Result<()> {
    private_parents(probe)?;
    // A conflicted merge can have a stage-0 index before completion.
    for marker in [
        "index.lock",
        "MERGE_HEAD",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "rebase-apply",
        "rebase-merge",
        "sequencer",
        "BISECT_START",
        "AUTO_MERGE",
    ] {
        idle(&probe.local, marker)?;
    }
    Ok(())
}

fn get_stamp(probe: &Probe) -> Result<Stamp> {
    check_directory(probe)?;
    index_stamp(probe)
}

fn index_stamp(probe: &Probe) -> Result<Stamp> {
    let mark = regular(&probe.local, "index")?.ok_or(Issue::Unsupported)?;
    if mark.0 != stamp(&probe.local, true)?.0 || mark.7 & 0o7022 != 0 {
        return Err(Issue::UnsafeEntry);
    }
    if mark.2 > MAX_INDEX_BYTES as u64 {
        return Err(Issue::Limit);
    }
    Ok(mark)
}

impl Probe {
    fn spelling(&self, check: &mut impl FnMut() -> bool) -> Result<()> {
        let mut exact = false;
        for (i, entry) in Dir::read_from(&self.local)
            .map_err(|_| Issue::Linkage)?
            .enumerate()
        {
            if !check() {
                return Err(Issue::Interrupted);
            }
            if i >= 514 {
                return Err(Issue::Limit);
            }
            let raw = entry.map_err(|_| Issue::Linkage)?;
            let name = raw.file_name().to_str().map_err(|_| Issue::Unsupported)?;
            if name.eq_ignore_ascii_case("index") {
                if exact || name != "index" {
                    return Err(Issue::Identity);
                }
                exact = true;
            }
            if name.eq_ignore_ascii_case("index.lock") {
                return Err(Issue::Busy);
            }
        }
        if !exact {
            return Err(Issue::Unsupported);
        }
        Ok(())
    }

    pub fn read_index(
        &self,
        anchor: &Anchor<'_>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Index> {
        self.read_staging(anchor, check, Purpose::Original)
    }

    pub fn read_index_v3(
        &self,
        anchor: &Anchor<'_>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Index> {
        self.read_staging(anchor, check, Purpose::Extended)
    }

    pub fn read_index_v4(
        &self,
        anchor: &Anchor<'_>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Index> {
        self.read_staging(anchor, check, Purpose::Compressed)
    }

    fn image_bytes(
        &self,
        mark: Stamp,
        check: &mut impl FnMut() -> bool,
        current: impl Fn(&Self) -> Result<Stamp>,
    ) -> Result<Zeroizing<Vec<u8>>> {
        let mut file =
            open_path(&self.local, Path::new("index"), false).map_err(|_| Issue::Identity)?;
        if stamp(&file, false)? != mark {
            return Err(Issue::Identity);
        }
        let n = usize::try_from(mark.2).map_err(|_| Issue::Limit)?;
        let mut data = Zeroizing::new(vec![0u8; n]);
        for piece in data.chunks_mut(16 * 1024) {
            if !check() {
                return Err(Issue::Interrupted);
            }
            file.read_exact(piece).map_err(|_| Issue::Identity)?;
        }
        if file.read(&mut [0]).map_err(|_| Issue::Identity)? != 0
            || stamp(&file, false)? != mark
            || current(self)? != mark
        {
            return Err(Issue::Identity);
        }
        Ok(data)
    }

    fn read_staging(
        &self,
        anchor: &Anchor<'_>,
        check: &mut impl FnMut() -> bool,
        purpose: Purpose,
    ) -> Result<Index> {
        self.spelling(check)?;
        let mark = get_stamp(self)?;
        let data = self.image_bytes(mark, check, get_stamp)?;
        let format = match purpose {
            Purpose::Publication => match data.get(4..8) {
                Some([0, 0, 0, 2]) => None,
                Some([0, 0, 0, 3]) => Some(Format::Dirc3),
                Some([0, 0, 0, 4]) => Some(Format::Dirc4),
                _ => return Err(Issue::Unsupported),
            },
            Purpose::Original => None,
            Purpose::Extended => Some(Format::Dirc3),
            Purpose::Compressed => Some(Format::Dirc4),
        };
        let (parsed, image) = match format {
            None => (index::parse(&data, check)?, "retained.index.image.v1"),
            Some(Format::Dirc3) => (index::parse_v3(&data, check)?, "retained.index.image.v3"),
            Some(Format::Dirc4) => (index::parse_v4(&data, check)?, "retained.index.image.v4"),
        };
        let seen = IndexWitness {
            format,
            recovery: None,
            conflicts: None,
            site: hash(&(site_domain(format), anchor))?,
            image: hash(&(image, mark, hex::encode(Sha256::digest(&*data))))?,
            semantic: parsed.semantic()?,
        };
        if get_stamp(self)? != mark {
            return Err(Issue::Identity);
        }
        Ok(Index {
            stamp: mark,
            seen,
            parsed,
        })
    }
}

impl Index {
    pub fn same(&self, other: &Self) -> bool {
        self.seen == other.seen && self.stamp == other.stamp
    }

    pub fn recheck(&self, probe: &Probe) -> Result<()> {
        if get_stamp(probe)? != self.stamp {
            return Err(Issue::Identity);
        }
        Ok(())
    }

    pub fn witness(&self) -> &IndexWitness {
        &self.seen
    }

    pub fn report(
        &self,
        sample: &Sample,
        published: &str,
        prior: Option<&IndexWitness>,
    ) -> Result<serde_json::Value> {
        let original = match prior {
            None => "unavailable",
            Some(old) if old.format != self.seen.format || old.site != self.seen.site => {
                return Err(Issue::Identity);
            }
            Some(old) if old.semantic != self.seen.semantic => "changed",
            Some(old) if old.image != self.seen.image => "metadata",
            Some(_) => "exact",
        };
        let disk = sample.tree.as_deref().ok_or(Issue::Unsupported)?;
        if !oid(published)
            || !oid(disk)
            || sample.blobs.len() != sample.files
            || (disk == self.parsed.tree) != (self.parsed.entries == sample.blobs)
        {
            return Err(Issue::Identity);
        }
        if self.parsed.v3() || self.parsed.v4() {
            let coverage = self.parsed.coverage(&sample.blobs)?;
            let mut view = serde_json::json!({
                "original":original, "staged":self.parsed.entries.len(),
                "knownEntriesMatchPublished":self.parsed.tree==published,
                "diskMatchesPublished":disk==published && sample.omitted==0, "coverage":coverage
            });
            if self.parsed.v4() {
                view["details"] = self.parsed.details(&sample.blobs)?;
            }
            return Ok(view);
        }
        let counts = self.parsed.compare(&sample.blobs)?;
        Ok(
            serde_json::json!({"original":original,"entries":self.parsed.entries.len(),
            "stagingMatchesPublished":self.parsed.tree==published,
            "diskMatchesPublished":disk==published && sample.omitted==0,"counts":counts}),
        )
    }
}

fn segment(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        && !name.contains("..")
        && !name.ends_with('.')
        && !name.to_ascii_lowercase().ends_with(".lock")
}

fn site_domain(format: Option<Format>) -> &'static str {
    match format {
        None => "retained.index.site.v1",
        Some(Format::Dirc3) => "retained.index.site.v3",
        Some(Format::Dirc4) => "retained.index.site.v4",
    }
}

impl IndexWitness {
    pub fn v3(&self) -> bool {
        self.format == Some(Format::Dirc3)
    }

    pub fn v4(&self) -> bool {
        self.format == Some(Format::Dirc4)
    }

    pub fn valid(&self, anchor: &Anchor<'_>) -> Result<bool> {
        let domain = if let Some(evidence) = &self.conflicts {
            if self.recovery.is_some() || !evidence.valid() {
                return Ok(false);
            }
            if evidence.mixed() {
                conflicts::MIXED_DOMAIN
            } else if evidence.ref_delta() {
                conflicts::REF_DOMAIN
            } else {
                conflicts::DOMAIN
            }
        } else {
            site_domain(self.format)
        };
        Ok(self.recovery.as_ref().is_none_or(public::Original::valid)
            && self.site == hash(&(domain, anchor))?
            && [&self.image, &self.semantic].iter().all(|v| {
                v.len() == 64
                    && v.bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                    && v.bytes().any(|b| b != b'0')
            }))
    }

    // Caller has the exact persisted task and checkout. Resolve only
    // that source. No supplied status path or sibling index is followed.
    #[cfg(test)]
    pub fn capture(
        repo: &Path,
        checkout: &Path,
        branch: &str,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Self> {
        let (mut index, _) = Self::capture_for(repo, checkout, branch, check, None)?;
        index.recovery = None;
        Ok(index)
    }

    pub fn capture_for(
        repo: &Path,
        checkout: &Path,
        branch: &str,
        check: &mut impl FnMut() -> bool,
        publication: Option<(&str, &str)>,
    ) -> Result<(Self, Option<String>)> {
        let prefix = format!("gitdir: {}/.git/worktrees/", absolute(repo)?);
        absolute(checkout)?;
        if !branch.split('/').all(segment)
            || branch.len() > 256
            || !branch.starts_with("taomni/") && !branch.starts_with("race/")
            || checkout.starts_with(repo)
            || repo.starts_with(checkout)
        {
            return Err(Issue::Unsupported);
        }
        let repository = root(repo).map_err(|_| Issue::Identity)?;
        let common = subdir(&repository, ".git")?.ok_or(Issue::Offline)?;
        let common_path = repo.join(".git");
        let parent =
            root(checkout.parent().ok_or(Issue::Identity)?).map_err(|_| Issue::Identity)?;
        let tree = root(checkout).map_err(|_| Issue::Identity)?;
        let forward = link(&tree, ".git")?.0;
        let name = forward
            .strip_prefix(&prefix)
            .filter(|v| segment(v))
            .ok_or(Issue::Linkage)?;
        let worktrees = subdir(&common, "worktrees")?.ok_or(Issue::Linkage)?;
        let admin = subdir(&worktrees, name)?.ok_or(Issue::Linkage)?;
        let head =
            exact_ref(&common, &format!("refs/heads/{branch}")).map_err(|_| Issue::Identity)?;
        let anchor = Anchor {
            repo,
            checkout,
            branch,
            admin: name,
            head: &head,
            common: &common_path,
            repo_id: &object(&repository)?,
            parent_id: &object(&parent)?,
            admin_id: &object(&admin)?,
            checkout_id: &object(&tree)?,
            common_digest: &hash(&(&common_path, object(&common)?))?,
        };
        let probe = anchor.verify(check)?;
        let stage = match probe.read_staging(&anchor, check, Purpose::Publication) {
            Ok(stage) => stage,
            Err(Issue::Unsupported | Issue::Busy) => {
                return conflicts::capture(&anchor, &probe, check, publication);
            }
            Err(reason) => return Err(reason),
        };
        // A missing or ineligible public object cannot erase the
        // independent index proof needed by older preservation paths.
        let recovery = stage.capture_public(&probe, check).ok();
        let published = publication.and_then(|(reference, tree)| {
            recovery.as_ref()?;
            probe.artifact(reference, tree).ok()
        });
        let after = anchor.verify(check)?;
        stage.recheck(&after)?;
        if after.stamp != probe.stamp || !check() {
            return Err(Issue::Identity);
        }
        let mut seen = stage.seen;
        seen.recovery = recovery;
        Ok((seen, published))
    }
}

#[cfg(test)]
pub(in crate::orchestration) use public::mixed_test_pair;
