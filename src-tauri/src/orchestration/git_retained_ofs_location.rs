//! Original OFS location proof. The complete selected closure, including
//! unselected delta bases, must reside exclusively in the very same
//! descriptor-stamped local pack/index. A subsequent reconstruction
//! cannot retrofit this evidence into a prior loose or direct witness.
use super::*;

pub(in super::super) struct OfsPacked {
    files: Files,
    dirs: Directories,
    fans: BTreeMap<String, Option<Stamp>>,
    selected: BTreeMap<tree::Oid, Kind>,
    members: BTreeMap<tree::Oid, Kind>,
    closure: ofs_index::Closure,
}

impl OfsPacked {
    pub(super) fn from_pair(
        probe: &Probe,
        selected: BTreeMap<tree::Oid, Kind>,
        pair: Pair,
        check: &mut impl FnMut() -> bool,
    ) -> Result<(Self, Zeroizing<Vec<u8>>)> {
        let Pair {
            dirs,
            root,
            files,
            bytes,
            index,
            expected,
            fans,
        } = pair;
        let catalog = ofs_index::Catalog::parse(&bytes, &index, &expected, check)?;
        let closure = catalog.select(&selected, check)?;
        let members = closure.kinds();
        // Inspect the entire base closure, not just conflict stages.
        // A newly appeared/modified selected fanout during parsing also
        // invalidates the original snapshot.
        let all_fans = inspect_absence(probe, &root, &members, dirs.common.0, check)?;
        if fans
            .iter()
            .any(|(key, stamp)| all_fans.get(key) != Some(stamp))
        {
            return Err(Issue::Identity);
        }
        let result = Self {
            files,
            dirs,
            fans: all_fans,
            selected,
            members,
            closure,
        };
        result.recheck(probe)?;
        if !check() {
            return Err(Issue::Interrupted);
        }
        Ok((result, bytes))
    }

    pub(in super::super) fn fingerprint(&self) -> Result<String> {
        let fans = self
            .fans
            .iter()
            .map(|(prefix, mark)| (prefix, mark.map(|s| (s.0, s.1, s.7))))
            .collect::<Vec<_>>();
        hash(&(
            "retained.conflict.ofs-pack.locations.v1",
            self.dirs.identities(),
            &self.files,
            fans,
            self.closure.fingerprint()?,
        ))
    }

    pub(in super::super) fn recheck(&self, probe: &Probe) -> Result<()> {
        recheck_locations(
            probe,
            &self.dirs,
            &self.files,
            &self.fans,
            self.members.keys().copied(),
        )?;
        // Detect changes during individual closure member checks. The
        // object root alone does not change when a fanout changes.
        let (dirs, root, _) = Directories::read(probe)?;
        if !self.dirs.same(&dirs) {
            return Err(Issue::Identity);
        }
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

    pub(in super::super) fn verify(
        &self,
        probe: &Probe,
        check: &mut impl FnMut() -> bool,
    ) -> Result<()> {
        if !check() {
            return Err(Issue::Interrupted);
        }
        self.recheck(probe)?;
        // Reparse the exact protected pack/index and prove the same
        // identities and complete closure before decoding one byte.
        let pair = Pair::read(probe, &self.selected, check)?;
        let (fresh, bytes) = Self::from_pair(probe, self.selected.clone(), pair, check)?;
        if fresh.fingerprint()? != self.fingerprint()?
            || !fresh.dirs.same(&self.dirs)
            || fresh.fans != self.fans
        {
            return Err(Issue::Identity);
        }
        fresh.closure.verify(&bytes, check)?;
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
