//! Original mixed same-pack OFS/REF location groundwork, not a storage classifier,
//! durable owner ticket or recovery permission. Use a freshly verified
//! original checkout Probe and only one exact local immutable pair.
use super::*;

pub(super) struct MixedPacked {
    files: Files,
    dirs: Directories,
    fans: BTreeMap<String, Option<Stamp>>,
    selected: BTreeMap<tree::Oid, Kind>,
    members: BTreeMap<tree::Oid, Kind>,
    closure: mixed_index::Closure,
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

type Loaded = (MixedPacked, Zeroizing<Vec<u8>>, Zeroizing<Vec<u8>>);

impl MixedPacked {
    // Explicit, independent reader only. Do not fall back to this after
    // a missing/rejected loose, direct, OFS or REF publication witness.
    pub(super) fn capture(
        probe: &Probe,
        selected: BTreeMap<tree::Oid, Kind>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Self> {
        Self::load(probe, selected, check).map(|(value, _, _)| value)
    }

    fn load(
        probe: &Probe,
        selected: BTreeMap<tree::Oid, Kind>,
        check: &mut impl FnMut() -> bool,
    ) -> Result<Loaded> {
        if !check() {
            return Err(Issue::Interrupted);
        }
        if selected.is_empty() || selected.len() > ofs_index::MAX_MEMBERS {
            return Err(Issue::Limit);
        }
        let pair = Pair::read(probe, &selected, check)?;
        Self::from_pair(probe, selected, pair, check)
    }

    // Consume exactly the one descriptor-read pair. This private helper
    // never classifies original publication or falls through from another
    // location proof.
    fn from_pair(
        probe: &Probe,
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
        found.recheck(probe)?;
        Ok((found, bytes, index))
    }

    pub(super) fn fingerprint(&self) -> Result<String> {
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
            self.dirs.identities(),
            &self.files,
            fans,
            self.closure.fingerprint()?,
        ))
    }

    pub(super) fn recheck(&self, probe: &Probe) -> Result<()> {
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

    pub(super) fn verify(&self, probe: &Probe, check: &mut impl FnMut() -> bool) -> Result<()> {
        if !check() {
            return Err(Issue::Interrupted);
        }
        self.recheck(probe)?;
        // Reopen the exact descriptor-stamped pair, independently parse
        // the same entire mixed graph and match the original exact witness
        // before decoding. Neither external Git nor another storage mode
        // can satisfy a missing or replaced original object.
        let (fresh, pack, index) = Self::load(probe, self.selected.clone(), check)?;
        if fresh.files != self.files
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
        self.recheck(probe)
    }

    #[cfg(test)]
    pub(super) fn test_members(&self) -> &BTreeMap<tree::Oid, Kind> {
        &self.members
    }
}
