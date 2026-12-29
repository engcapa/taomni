//! Narrow a single numbered Agent file that prevents finishing a committed
//! rotation. Never restore, publish, move, clean up or repair the journal.
//! An ordinary previous-copy or restore-parent review cannot enter here.
use super::*;
use crate::committed_journal::{JournalMember, JournalReview, LIMIT, NOTES, Plan, SESSION};
use sha2::{Digest, Sha256};

#[path = "windows_journal_guards.rs"]
mod guards;
use guards::{Profile as PinnedProfile, Region, exact, item, note, size, verify_hash};

fn numbered(
    directory: &Folder,
    volume: u32,
    ordinal: u32,
    role: Role,
    write: bool,
) -> io::Result<Entry> {
    if write && role != Role::Target {
        return Err(unsafe_object());
    }
    let label = ordinal.to_string();
    let root = &directory.pin.dir;
    let access = READ | if write { WRITE_DAC } else { 0 };
    let file = root.open_child(&label, access, 0, OPEN, None)?;
    if named(&file, false, &label)?.volume_serial_number != volume {
        return Err(unsafe_object());
    }
    let proof = Evidence::read(&root.identity, &file, false, role)?;
    Ok(Entry { file, proof })
}

fn permitted(name: &str) -> Role {
    if MEMBERS.contains(&name) {
        Role::Target
    } else {
        Role::Private
    }
}

struct Journal {
    base: PinnedProfile,
    plan: Plan,
    staged: Region,
    databases: Region,
    outer: Outer,
    rolling: Region,
    saved: Region,
    previous: Option<Region>,
    entries: BTreeMap<u32, Entry>,
}

impl Journal {
    fn open(path: &Path) -> io::Result<Self> {
        let (base, plan) = PinnedProfile::open(path)?;
        let volume = base.volume;
        let staged = Region::open(path.join(STAGED), [], volume)?;
        let databases = Region::open(
            staged.path.join(DATABASES),
            plan.stage.keys().copied(),
            volume,
        )?;
        let outer = Outer::open(path, &base.owner)?.ok_or_else(unsafe_object)?;
        if outer.backups.proof.state() != State::Private
            || !candidates(&outer, &|| true)?.contains(&plan.id)
        {
            return Err(unsafe_object());
        }
        let rolling = Region::open(
            outer.path.join(ROLLING),
            MEMBERS.into_iter().chain(SESSION).chain(NOTES),
            volume,
        )?;
        let saved = Region::open(outer.path.join(format!("restore-{}", plan.id)), [], volume)?;
        // The original finish() can create this folder before discovering
        // a shared saved member. An empty name never proves origin. Only
        // the private committed journal and complete inputs authorize it.
        let folder = saved.path.join(PREVIOUS);
        let previous = present(&folder)?
            .then(|| Region::open(folder, [], volume))
            .transpose()?;
        let mut entries = BTreeMap::new();
        for (&ordinal, record) in &plan.numbered {
            let entry = numbered(
                &saved.folder,
                volume,
                ordinal,
                permitted(record.name),
                false,
            )?;
            entries.insert(ordinal, entry);
        }
        Ok(Self {
            base,
            plan,
            staged,
            databases,
            outer,
            rolling,
            saved,
            previous,
            entries,
        })
    }

    fn verify_bytes(&self) -> io::Result<()> {
        let mut left = LIMIT;
        for (name, (expected, bytes)) in &self.plan.stage {
            let file = item(&self.databases.entries, name)?;
            if size(file)? != *bytes {
                return Err(unsafe_object());
            }
            verify_hash(file, expected, &mut left, true)?;
        }
        // No prior member may have moved yet. An incomplete publication
        // needs independent recovery and cannot reuse this permission.
        for (index, name) in MEMBERS.into_iter().enumerate() {
            match (&self.plan.previous[index], &self.rolling.entries[name]) {
                (None, None) => {}
                (Some(sha), Some(entry)) => verify_hash(&entry.file, sha, &mut left, index == 0)?,
                _ => return Err(unsafe_object()),
            }
        }
        for family in [SESSION, NOTES] {
            if self.rolling.entries[family[0]].is_none()
                && family[1..]
                    .iter()
                    .any(|n| self.rolling.entries[*n].is_some())
            {
                return Err(unsafe_object());
            }
        }
        for (ordinal, record) in &self.plan.numbered {
            let entry = self.entries.get(ordinal).ok_or_else(unsafe_object)?;
            verify_hash(
                &entry.file,
                &record.sha256,
                &mut left,
                record.name.ends_with(".db"),
            )?;
        }
        Ok(())
    }

    fn snapshot(&self, changed: Option<u32>) -> io::Result<Vec<u8>> {
        let base = &self.base;
        let mut out = base.check()?;
        self.outer.check(&base.owner)?;
        note(
            &self.outer.backups,
            &base.owner,
            BACKUPS,
            base.volume,
            &mut out,
        )?;
        if !candidates(&self.outer, &|| true)?.contains(&self.plan.id) {
            return Err(unsafe_object());
        }
        for dir in [&self.staged, &self.databases, &self.rolling, &self.saved] {
            dir.check(base, &mut out)?;
        }
        exact(&self.staged.path, [DATABASES.to_owned()])?;
        exact(
            &self.databases.path,
            self.plan.stage.keys().map(|name| (*name).to_owned()),
        )?;
        exact(
            &self.rolling.path,
            self.rolling
                .entries
                .iter()
                .filter(|(_, v)| v.is_some())
                .map(|(name, _)| (*name).to_owned()),
        )?;
        if let Some(dir) = &self.previous {
            dir.check(base, &mut out)?;
            exact(&dir.path, [])?;
        }
        exact(
            &self.saved.path,
            self.plan
                .numbered
                .keys()
                .map(u32::to_string)
                .chain(self.previous.as_ref().map(|_| PREVIOUS.to_owned())),
        )?;
        let owner = &base.owner.profile.pin.dir.identity;
        for (&ordinal, record) in &self.plan.numbered {
            let label = ordinal.to_string();
            let entry = self.entries.get(&ordinal).ok_or_else(unsafe_object)?;
            if named(&entry.file, false, &label)?.volume_serial_number != base.volume {
                return Err(unsafe_object());
            }
            entry
                .proof
                .verify(owner, &entry.file, false, permitted(record.name))?;
            out.extend_from_slice(&ordinal.to_le_bytes());
            out.extend_from_slice(record.name.as_bytes());
            out.push(0);
            if Some(ordinal) == changed {
                // Only this one descriptor and ChangeTime may differ.
                out.extend_from_slice(&entry.proof.object);
            } else {
                append_entry(&mut out, &label, Some(&entry.proof));
                stamp(&mut out, &entry.file)?;
            }
        }
        Ok(out)
    }

    fn review(&self) -> io::Result<JournalReview> {
        let mut result = JournalReview {
            id: self.plan.id.clone(),
            members: vec![],
            guarded_files: 0,
        };
        for (&ordinal, record) in &self.plan.numbered {
            if permitted(record.name) != Role::Target {
                result.guarded_files += 1;
                continue;
            }
            let entry = self.entries.get(&ordinal).ok_or_else(unsafe_object)?;
            result.members.push(JournalMember {
                ordinal,
                name: record.name,
                bytes: size(&entry.file)?,
                change: entry.proof.change,
            });
        }
        Ok(result)
    }

    fn protect(
        mut self,
        target: &JournalMember,
        mut expected: JournalReview,
        approved: &[u8],
    ) -> io::Result<JournalReview> {
        let n = target.ordinal;
        let Some(record) = self.plan.numbered.get(&n) else {
            return Err(unsafe_object());
        };
        if !target.change
            || record.name != target.name
            || permitted(record.name) != Role::Target
            || self.snapshot(None)? != approved
        {
            return Err(unsafe_object());
        }
        let fixed = self.snapshot(Some(n))?;
        // Keep every other handle and directory pinned. Acquire WRITE_DAC
        // only on this ordinal after both independent declarations, then
        // recheck the object ID, previous ACL, ChangeTime and exact bytes.
        let prior = self.entries.remove(&n).ok_or_else(unsafe_object)?;
        drop(prior.file);
        let elevated = numbered(&self.saved.folder, self.base.volume, n, Role::Target, true)?;
        if elevated.proof != prior.proof {
            return Err(unsafe_object());
        }
        self.entries.insert(n, elevated);
        self.verify_bytes()?;
        let id = &self.base.owner.profile.pin.dir.identity;
        let descriptor = Descriptor::from_sddl(&id.private_file_sddl())?;
        if self.snapshot(None)? != approved {
            return Err(unsafe_object());
        }
        let entry = self.entries.get_mut(&n).ok_or_else(unsafe_object)?;
        entry.proof.protect(id, &entry.file, false, &descriptor)?;
        self.verify_bytes()?;
        let row = expected
            .members
            .iter_mut()
            .find(|m| m.ordinal == n)
            .ok_or_else(unsafe_object)?;
        row.change = false;
        if self.snapshot(Some(n))? != fixed || self.review()? != expected {
            return Err(unsafe_object());
        }
        Ok(expected)
    }
}

/// Only the caller's explicit selection can authorize one DACL change.
/// The raw evidence includes private ACLs and identities. Hash it locally
/// and never display or persist it. An interrupted call requires re-review.
pub fn review_committed_agent_member(
    path: &Path,
    selected: Option<(&str, u32)>,
    confirm: impl FnOnce(&JournalReview, &[u8]) -> bool,
) -> io::Result<Option<JournalReview>> {
    if selected.is_some_and(|(id, n)| !valid_id(id) || n >= 12) {
        return Err(unsafe_object());
    }
    let journal = Journal::open(path)?;
    let proof = journal.snapshot(None)?;
    journal.verify_bytes()?;
    let review = journal.review()?;
    if journal.snapshot(None)? != proof {
        return Err(unsafe_object());
    }
    if !confirm(&review, &proof) {
        return Ok(None);
    }
    let Some(target) = selected.and_then(|(id, n)| review.find(id, n)).cloned() else {
        return Ok(None);
    };
    journal.protect(&target, review, &proof).map(Some)
}
