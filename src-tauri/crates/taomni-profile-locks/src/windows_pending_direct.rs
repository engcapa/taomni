//! A consumed, in-memory continuation of the original authorized cleanup.
//! No constructor accepts a journal, UUID, user selection or saved hash.
//! The only code retaining these handles is the direct restore itself.
use super::*;

/// An authorized direct cleanup may continue after removal of the
/// instruction. This value is deliberately neither Clone nor Deserialize.
pub struct Direct {
    pub(super) path: PathBuf,
    pub(super) profile: [u8; 32],
    pub(super) plan: Plan,
    pub(super) controls: Entries,
    pub(super) rolling: Region,
    pub(super) saved: Region,
    pub(super) previous: Region,
    pub(super) files: BTreeMap<u32, Entry>,
    pub(super) initial: [u8; 32],
    pub(super) manifest: Staged,
    pub(super) package: Package,
    pub(super) commit: [u8; 32],
    pub(super) record: [u8; 32],
}

// The original pair must actually have been published. Pin the two
// private, exact, non-aliased files before disposing any staged primary.
// Their values come from the committing process, never from this lookup.
struct Witness {
    file: Entry,
    name: String,
    change: Vec<u8>,
    expected: [u8; 32],
}

impl Witness {
    fn open(parent: &Outer, kind: &'static str, id: &str, expected: [u8; 32]) -> io::Result<Self> {
        if !matches!(kind, "commit" | "stage") {
            return Err(unsafe_object());
        }
        let name = format!("agent-{kind}-{id}.sha256");
        let folder = &parent.backups.pin.dir;
        let handle = folder.open_child(&name, READ, 0, OPEN, None)?;
        let proof = Evidence::read(&folder.identity, &handle, false, Role::Private)?;
        let mut change = Vec::new();
        stamp(&mut change, &handle)?;
        Ok(Self {
            file: Entry {
                file: handle,
                proof,
            },
            name,
            change,
            expected,
        })
    }

    fn verify(&self, owner: &Owner, volume: u32) -> io::Result<()> {
        let handle = &self.file.file;
        self.file.proof.verify(
            &owner.profile.pin.dir.identity,
            handle,
            false,
            Role::Private,
        )?;
        let mut stamp_now = Vec::new();
        stamp(&mut stamp_now, handle)?;
        if named(handle, false, &self.name)?.volume_serial_number != volume
            || stamp_now != self.change
            || document(handle, 65)?.as_slice()
                != format!("{}\n", hex::encode(self.expected)).as_bytes()
        {
            return Err(unsafe_object());
        }
        Ok(())
    }
}

impl Direct {
    fn originals(&self, left: &mut u64) -> io::Result<()> {
        // Hold these exclusive handles until the entire direct operation
        // returns. Check original bytes as well as object identity.
        for (slot, record) in &self.plan.numbered {
            let value = self.files.get(slot).ok_or_else(unsafe_object)?;
            let primary = record.name.ends_with(".db");
            verify_hash(&value.file, &record.sha256, left, primary)?;
            verify_hash(
                item(&self.rolling.entries, record.name)?,
                &record.sha256,
                left,
                primary,
            )?;
        }
        for (position, name) in MEMBERS.into_iter().enumerate() {
            if let Some(sha) = &self.plan.previous[position] {
                verify_hash(
                    item(&self.previous.entries, name)?,
                    sha,
                    left,
                    position == 0,
                )?;
            }
        }
        Ok(())
    }

    fn receipts(&self, owner: &Owner) -> io::Result<[Witness; 2]> {
        let outer = Outer::open(&self.path, owner)?.ok_or_else(unsafe_object)?;
        let items = [
            Witness::open(&outer, "commit", &self.plan.id, self.commit)?,
            Witness::open(&outer, "stage", &self.plan.id, self.record)?,
        ];
        outer.check(owner)?;
        Ok(items)
    }

    fn group(
        &self,
        owner: &Owner,
        volume: u32,
        package: [u8; 32],
        left: &mut u64,
    ) -> io::Result<[u8; 32]> {
        if self.profile != site(owner)? || self.controls[INTENT].is_some() {
            return Err(unsafe_object());
        }
        let mut first = Vec::new();
        guards::records(&owner.profile.pin, &self.controls, volume, &mut first)?;
        let journal = document(item(&self.controls, JOURNAL)?, CONTROL_LIMIT)?;
        let digest: [u8; 32] = Sha256::digest(journal.as_slice()).into();
        if self.commit != digest {
            return Err(unsafe_object());
        }
        let outer = Outer::open(&self.path, owner)?.ok_or_else(unsafe_object)?;
        let original = Original {
            owner,
            plan: &self.plan,
            active: &self.controls,
            outer: &outer,
            rolling: &self.rolling,
            saved: &self.saved,
            previous: &self.previous,
            numbered: &self.files,
        };
        if original.signature(self.commit, self.initial, left)? != self.record {
            return Err(unsafe_object());
        }
        let result = if package == self.initial {
            self.record
        } else {
            original.signature(self.commit, package, left)?
        };
        let mut last = Vec::new();
        guards::records(&owner.profile.pin, &self.controls, volume, &mut last)?;
        if first != last {
            return Err(unsafe_object());
        }
        Ok(result)
    }

    /// Replace the direct path's existing recursive removal of these
    /// exact staged primaries and their two ordinary empty directories.
    /// The callback receives only completed, verified transitions. It
    /// cannot choose a path, change the order, retry or issue a ticket.
    pub fn finish_cleanup(
        self,
        observed: impl FnMut(&str, usize, [u8; 32]) -> io::Result<()>,
    ) -> io::Result<()> {
        self.finish_recorded(observed).map(drop)
    }

    /// The caller can publish this final receipt only after the last
    /// primary and both empty directories have been disposed. No observer
    /// or interrupted prefix can acquire the final value.
    pub fn finish_recorded(
        mut self,
        mut observed: impl FnMut(&str, usize, [u8; 32]) -> io::Result<()>,
    ) -> io::Result<(String, [u8; 32])> {
        let owner = Owner::open(&self.path)?;
        let volume = identified(&owner.profile.pin.dir.handle, true)?.volume_serial_number;
        let all = pending_primaries(&self.plan).ok_or_else(unsafe_object)?;
        let mut left = LIMIT;
        if !(1..=3).contains(&all.len())
            || all.len() != self.manifest.len()
            || self
                .package
                .verify_original(&owner, volume, &all, &self.manifest, &mut left)?
                != self.initial
        {
            return Err(unsafe_object());
        }
        let receipts = self.receipts(&owner)?;
        let pair = || -> io::Result<()> {
            for item in &receipts {
                item.verify(&owner, volume)?;
            }
            Ok(())
        };
        pair()?;
        self.originals(&mut left)?;
        for step in 1..all.len() {
            pair()?;
            let phase = StagePrefix::from_plan(&self.plan, step).ok_or_else(unsafe_object)?;
            self.group(&owner, volume, self.initial, &mut left)?;
            let surviving =
                self.package
                    .remove_next(&owner, volume, phase, &self.manifest, &mut left)?;
            let bound = verified_tail::package_binding(self.commit, self.record, phase, surviving);
            let proof = self.group(&owner, volume, bound, &mut left)?;
            if [self.commit, self.record, [0; 32]].contains(&proof) {
                return Err(unsafe_object());
            }
            pair()?;
            observed(&self.plan.id, step, proof)?;
            pair()?;
            // A record write may have changed only its backup directory's
            // timestamp. Recheck the same immutable backup identities and
            // every remaining primary before permitting another deletion.
            let current = self.package.verify_original(
                &owner,
                volume,
                phase.remaining,
                &self.manifest,
                &mut left,
            )?;
            if current != surviving || self.group(&owner, volume, bound, &mut left)? != proof {
                return Err(unsafe_object());
            }
        }
        pair()?;
        let completed = copies::completion(self.commit, self.record, all.len())?;
        let proof = self.group(&owner, volume, completed, &mut left)?;
        if [self.commit, self.record, self.initial, completed, [0; 32]].contains(&proof) {
            return Err(unsafe_object());
        }
        pair()?;
        self.package
            .finish_original(&owner, volume, &self.manifest, &mut left)?;
        if present(&self.path.join(STAGED))? || present(&self.path.join(INTENT))? {
            return Err(unsafe_object());
        }
        pair()?;
        Ok((self.plan.id, proof))
    }
}
