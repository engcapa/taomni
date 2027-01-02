//! Original mixed same-pack OFS/REF location groundwork, not a storage classifier,
//! durable owner ticket or recovery permission. Require the exact original
//! checkout Anchor, freshly verified around a single immutable local pair.
use super::*;

pub(in super::super) struct MixedPacked {
    origin: Origin,
    files: Files,
    dirs: Directories,
    fans: BTreeMap<String, Option<Stamp>>,
    selected: BTreeMap<tree::Oid, Kind>,
    members: BTreeMap<tree::Oid, Kind>,
    closure: mixed_index::Closure,
}

// Bind stable original path/registration identities separately from the
// live directory stamps. Probe descriptors alone cannot detect a detached
// common directory when its repository *ancestor* is renamed. This new
// helper owns a fresh Anchor verification at both observation boundaries;
// older location helpers and original receipt formats are unchanged.
#[derive(PartialEq, Eq)]
pub(super) struct Origin {
    binding: String,
    repo: Stamp,
    parent: Stamp,
    worktrees: Stamp,
    admin: Stamp,
}

impl Origin {
    fn binding(anchor: &Anchor<'_>) -> Result<String> {
        hash(&("retained.conflict.mixed-anchor.v1", anchor))
    }

    pub(super) fn read(anchor: &Anchor<'_>, probe: &Probe) -> Result<Self> {
        let repo = root(anchor.repo).map_err(|_| Issue::Offline)?;
        let parent = root(anchor.checkout.parent().ok_or(Issue::Unsupported)?)
            .map_err(|_| Issue::Offline)?;
        if object(&repo)? != anchor.repo_id
            || object(&parent)? != anchor.parent_id
            || object(&probe.local)? != anchor.admin_id
            || object(&probe.checkout)? != anchor.checkout_id
            || hash(&(anchor.common, object(&probe.common)?))? != anchor.common_digest
        {
            return Err(Issue::Identity);
        }
        let device = stamp(&probe.common, true)?.0;
        // Require the original protected caller-owned directory chain.
        for dir in [&repo, &parent, &probe.worktrees, &probe.local] {
            directory(dir, device)?;
        }
        Ok(Self {
            binding: Self::binding(anchor)?,
            repo: stamp(&repo, true)?,
            parent: stamp(&parent, true)?,
            worktrees: stamp(&probe.worktrees, true)?,
            admin: stamp(&probe.local, true)?,
        })
    }

    fn identities(&self) -> (&str, [DirectoryId; 4]) {
        let id = |s: Stamp| (s.0, s.1, s.7);
        (
            &self.binding,
            [self.repo, self.parent, self.worktrees, self.admin].map(id),
        )
    }
}

// The shared location check excludes alternate stores and the ordinary
// alternate writer lock. Also reject a pending HTTP alternate change in
// this distinct mixed mode. The shared direct/OFS readers are unchanged.
fn alternate_guard(root: &File, device: u64, inspect: bool) -> Result<()> {
    if let Some(info) = subdir(root, "info")? {
        if inspect {
            let mut left = 4096;
            tree::exact_spelling(&info, "http-alternates.lock", &mut left)?;
        }
        for name in [
            "alternates",
            "http-alternates",
            "alternates.lock",
            "http-alternates.lock",
        ] {
            idle(&info, name)?;
        }
        directory(&info, device)?;
    }
    Ok(())
}

pub(super) type Loaded = (MixedPacked, Zeroizing<Vec<u8>>, Zeroizing<Vec<u8>>);

impl MixedPacked {
    // Explicit, independent reader only. Do not fall back to this after
    // a missing/rejected loose, direct, OFS or REF publication witness.
    pub(super) fn capture(
        anchor: &Anchor<'_>,
        selected: BTreeMap<tree::Oid, Kind>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Self> {
        Self::load(anchor, selected, check).map(|(value, _, _)| value)
    }

    fn load(
        anchor: &Anchor<'_>,
        selected: BTreeMap<tree::Oid, Kind>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Loaded> {
        if !check() {
            return Err(Issue::Interrupted);
        }
        if selected.is_empty() || selected.len() > ofs_index::MAX_MEMBERS {
            return Err(Issue::Limit);
        }
        let probe = anchor.verify(check)?;
        let origin = Origin::read(anchor, &probe)?;
        let pair = Pair::read(&probe, &selected, check)?;
        Self::from_pair(anchor, &probe, origin, selected, pair, check)
    }

    // Consume exactly the one descriptor-read pair. This private helper
    // never classifies original publication or falls through from another
    // location proof.
    pub(super) fn from_pair(
        anchor: &Anchor<'_>,
        probe: &Probe,
        origin: Origin,
        selected: BTreeMap<tree::Oid, Kind>,
        pair: Pair,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Loaded> {
        if !check() {
            return Err(Issue::Interrupted);
        }
        if selected.is_empty() || selected.len() > ofs_index::MAX_MEMBERS {
            return Err(Issue::Limit);
        }
        let Pair {
            dirs,
            root,
            files,
            bytes,
            index,
            expected,
            fans,
        } = pair;
        // Exact pair location and checksum-bound typed mixed graph. No
        // object body decode or Git lookup during original capture.
        let closure = mixed_index::Catalog::parse(&bytes, &index, &expected, check)?
            .select(&selected, check)?;
        let members = closure.kinds();
        let all_fans = inspect_absence(probe, &root, &members, dirs.common.0, check)?;
        alternate_guard(&root, dirs.common.0, true)?;
        if fans
            .iter()
            .any(|(key, stamp)| all_fans.get(key) != Some(stamp))
        {
            return Err(Issue::Identity);
        }
        let found = Self {
            origin,
            files,
            dirs,
            fans: all_fans,
            selected,
            members,
            closure,
        };
        if !check() {
            return Err(Issue::Interrupted);
        }
        found.recheck_probe(probe)?;
        // Never treat detached original descriptors as current locations.
        // Reopen the actual registered path and recheck all locations.
        found.recheck_anchor(anchor, Some(&probe.stamp), check)?;
        Ok((found, bytes, index))
    }

    pub(in super::super) fn fingerprint(&self) -> Result<String> {
        // Entire immutable pair and exact file stamps, original root and
        // every member's fanout identity. Full directory stamps are also
        // required for the live observation throughout capture/verify.
        // A distinct domain prevents an old location proof being treated
        // as mixed evidence, irrespective of reconstructible object IDs.
        let fans = self
            .fans
            .iter()
            .map(|(prefix, mark)| (prefix, mark.map(|s| (s.0, s.1, s.7))))
            .collect::<Vec<_>>();
        hash(&(
            "retained.conflict.mixed-pack.locations.v1",
            self.origin.identities(),
            self.dirs.identities(),
            &self.files,
            fans,
            self.closure.fingerprint()?,
        ))
    }

    pub(super) fn recheck(
        &self,
        anchor: &Anchor<'_>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<()> {
        self.recheck_anchor(anchor, None, check)
    }

    // Original publication's enclosing index/marker observation must be
    // the same verified Probe, not a newly substituted registration.
    pub(in super::super) fn recheck_publication(
        &self,
        probe: &Probe,
        anchor: &Anchor<'_>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<()> {
        self.recheck_anchor(anchor, Some(&probe.stamp), check)
    }

    fn recheck_anchor(
        &self,
        anchor: &Anchor<'_>,
        previous_probe: Option<&str>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<()> {
        if !check() {
            return Err(Issue::Interrupted);
        }
        if self.origin.binding != Origin::binding(anchor)? {
            return Err(Issue::Identity);
        }
        let probe = anchor.verify(check)?;
        if previous_probe.is_some_and(|old| old != probe.stamp)
            || Origin::read(anchor, &probe)? != self.origin
        {
            return Err(Issue::Identity);
        }
        self.recheck_probe(&probe)?;
        // Reopen root and checkout-parent paths, not just their retained
        // descriptors, after the bounded complete-closure site check.
        if Origin::read(anchor, &probe)? != self.origin {
            return Err(Issue::Identity);
        }
        Ok(())
    }

    fn recheck_probe(&self, probe: &Probe) -> Result<()> {
        recheck_locations(
            probe,
            &self.dirs,
            &self.files,
            &self.fans,
            self.members.keys().copied(),
        )?;
        // No loose lookup, alternate or replacement fanout can provide
        // even an unselected ancestor. Check every original fanout again
        // after iterating the full mixed dependency closure.
        let (dirs, root, _) = Directories::read(probe)?;
        if !self.dirs.same(&dirs) {
            return Err(Issue::Identity);
        }
        alternate_guard(&root, dirs.common.0, false)?;
        for (prefix, before) in &self.fans {
            let current = subdir(&root, prefix)?
                .as_ref()
                .map(|d| stamp(d, true))
                .transpose()?;
            if current != *before {
                return Err(Issue::Identity);
            }
        }
        let (last, _, pack) = Directories::read(probe)?;
        if !self.dirs.same(&last)
            || regular(&pack, &format!("{}.pack", self.files.name))? != Some(self.files.pack)
            || regular(&pack, &format!("{}.idx", self.files.name))? != Some(self.files.index)
        {
            return Err(Issue::Identity);
        }
        Ok(())
    }

    pub(super) fn verify(
        &self,
        anchor: &Anchor<'_>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<()> {
        if !check() {
            return Err(Issue::Interrupted);
        }
        self.recheck(anchor, check)?;
        // Reopen the exact descriptor-stamped pair, independently parse
        // the same entire mixed graph and match the original exact witness
        // before decoding. Neither external Git nor another storage mode
        // can satisfy a missing or replaced original object.
        let (fresh, pack, index) = Self::load(anchor, self.selected.clone(), check)?;
        if fresh.origin != self.origin
            || fresh.files != self.files
            || !fresh.dirs.same(&self.dirs)
            || fresh.fans != self.fans
            || fresh.selected != self.selected
            || fresh.members != self.members
            || fresh.closure != self.closure
            || fresh.fingerprint()? != self.fingerprint()?
        {
            return Err(Issue::Identity);
        }
        fresh.closure.verify(&pack, &index, check)?;
        if !check() {
            return Err(Issue::Interrupted);
        }
        self.recheck(anchor, check)
    }

    #[cfg(test)]
    pub(super) fn test_members(&self) -> &BTreeMap<tree::Oid, Kind> {
        &self.members
    }
}
