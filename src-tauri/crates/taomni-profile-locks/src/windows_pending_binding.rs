//! Proof for the direct restore and for its one offline review. Neither
//! an archive name nor the surviving journal can mint the other half.
use super::*;
use crate::committed_journal::{
    CONTROL_LIMIT, REMAINDER_LIMIT, STATE_LIMIT, Staged, parse_closed, pending_manifest,
    pending_primaries,
};
use guards::{PROFILE_STATE, document};
#[path = "windows_pending_direct.rs"]
mod closing;
pub use closing::Direct;

fn directory(sink: &mut Sha256, name: &str, folder: &Folder, owner: &Owner) -> io::Result<()> {
    folder.verify(&owner.profile.pin.dir.identity)?;
    if folder.proof.change {
        return Err(unsafe_object());
    }
    let info = identified(&folder.pin.dir.handle, true)?;
    sink.update(name.as_bytes());
    sink.update([0]);
    // Removing restore_intent.json updates the profile directory time.
    // Bind its original volume, file ID and creation instead.
    for word in [
        info.volume_serial_number,
        info.index_high,
        info.index_low,
        info.creation_time[0],
        info.creation_time[1],
    ] {
        sink.update(word.to_le_bytes());
    }
    Ok(())
}

pub(super) fn site(owner: &Owner) -> io::Result<[u8; 32]> {
    owner.check()?;
    let mut sink = Sha256::new();
    sink.update(b"taomni.agent.pending.owner.v1\0");
    sink.update(
        owner
            .profile
            .pin
            .dir
            .identity
            .private_file_sddl()
            .as_bytes(),
    );
    sink.update([0]);
    directory(&mut sink, ".", &owner.profile, owner)?;
    sink.update(Sha256::digest(&owner.ancestors));
    Ok(sink.finalize().into())
}

struct Original<'a> {
    owner: &'a Owner,
    plan: &'a Plan,
    active: &'a Entries,
    outer: &'a Outer,
    rolling: &'a Region,
    saved: &'a Region,
    previous: &'a Region,
    numbered: &'a BTreeMap<u32, Entry>,
}

fn file(sink: &mut Sha256, owner: &Owner, name: &str, value: &Entry) -> io::Result<()> {
    record_file(sink, owner, name, value, Role::Private)
}

fn record_file(
    sink: &mut Sha256,
    owner: &Owner,
    name: &str,
    value: &Entry,
    role: Role,
) -> io::Result<()> {
    let id = &owner.profile.pin.dir.identity;
    value.proof.verify(id, &value.file, false, role)?;
    let volume = identified(&owner.profile.pin.dir.handle, true)?.volume_serial_number;
    if named(&value.file, false, name)?.volume_serial_number != volume {
        return Err(unsafe_object());
    }
    sink.update(name.as_bytes());
    sink.update([0]);
    sink.update(&value.proof.object);
    Ok(())
}

impl Original<'_> {
    fn signature(
        &self,
        commit: [u8; 32],
        package: [u8; 32],
        left: &mut u64,
    ) -> io::Result<[u8; 32]> {
        self.signature_for(commit, package, left, Inspection::Standard)
    }

    fn signature_for(
        &self,
        commit: [u8; 32],
        package: [u8; 32],
        left: &mut u64,
        mode: Inspection,
    ) -> io::Result<[u8; 32]> {
        let mut sink = Sha256::new();
        sink.update(b"taomni.agent.pending.committed.v1\0");
        sink.update(site(self.owner)?);
        sink.update(commit);
        sink.update(package);
        sink.update(self.plan.id.as_bytes());
        let names = pending_primaries(self.plan).ok_or_else(unsafe_object)?;
        for name in [PROFILE_STATE, JOURNAL] {
            let entry = self.active[name].as_ref().ok_or_else(unsafe_object)?;
            file(&mut sink, self.owner, name, entry)?;
        }
        let mut cap = REMAINDER_LIMIT;
        for family in [MEMBERS, SESSION, NOTES] {
            if !names.contains(&family[0]) {
                continue;
            }
            if family[1..].iter().any(|name| self.active[*name].is_some()) {
                return Err(unsafe_object());
            }
            let entry = self.active[family[0]].as_ref().ok_or_else(unsafe_object)?;
            file(&mut sink, self.owner, family[0], entry)?;
            cap = cap
                .checked_sub(size(&entry.file)?)
                .ok_or_else(unsafe_object)?;
            sink.update(guards::hash_file(&entry.file, left, true)?.as_bytes());
        }
        self.outer.check(self.owner)?;
        directory(&mut sink, BACKUPS, &self.outer.backups, self.owner)?;
        for (name, folder) in [
            (ROLLING, &self.rolling.folder),
            ("numbered", &self.saved.folder),
            (PREVIOUS, &self.previous.folder),
        ] {
            directory(&mut sink, name, folder, self.owner)?;
        }
        let moved = MEMBERS.map(|name| self.previous.entries[name].is_some());
        let visible = MEMBERS.map(|name| self.rolling.entries[name].is_some());
        let progress = self
            .plan
            .published_rotation(moved, visible)
            .ok_or_else(unsafe_object)?;
        self.plan
            .closed_companions(|name| self.rolling.entries[name].is_some())
            .ok_or_else(unsafe_object)?;
        exact(
            &self.previous.path,
            progress.moved.iter().map(|v| (*v).to_owned()),
        )?;
        exact(
            &self.rolling.path,
            self.plan.numbered.values().map(|v| v.name.to_owned()),
        )?;
        exact(
            &self.saved.path,
            self.plan
                .numbered
                .keys()
                .map(u32::to_string)
                .chain([PREVIOUS.to_owned()]),
        )?;
        for region in [self.previous, self.rolling] {
            sink.update(b"family\0");
            for (name, value) in &region.entries {
                if let Some(entry) = value {
                    let role = if mode == Inspection::Copies {
                        permitted(name)
                    } else {
                        Role::Private
                    };
                    record_file(&mut sink, self.owner, name, entry, role)?;
                }
            }
        }
        for (n, record) in &self.plan.numbered {
            let entry = self.numbered.get(n).ok_or_else(unsafe_object)?;
            // Only the original pending readers with a complete second
            // record can observe a read-shared numbered Agent file.
            let role = if mode != Inspection::Standard {
                permitted(record.name)
            } else {
                Role::Private
            };
            record_file(&mut sink, self.owner, &n.to_string(), entry, role)?;
        }
        self.owner.check()?;
        Ok(sink.finalize().into())
    }
}

pub(super) fn verify(
    journal: &Journal,
    commit: [u8; 32],
    stage: [u8; 32],
    left: &mut u64,
) -> io::Result<[u8; 32]> {
    if journal.mode != Inspection::Standard {
        return Err(unsafe_object());
    }
    verify_mode(journal, commit, stage, left)
}

pub(super) fn verify_mode(
    journal: &Journal,
    commit: [u8; 32],
    stage: [u8; 32],
    left: &mut u64,
) -> io::Result<[u8; 32]> {
    Original {
        owner: &journal.base.owner,
        plan: &journal.plan,
        active: &journal.base.controls,
        outer: &journal.outer,
        rolling: &journal.rolling,
        saved: &journal.saved,
        previous: journal.previous.as_ref().ok_or_else(unsafe_object)?,
        numbered: &journal.entries,
    }
    .signature_for(commit, stage, left, journal.mode)
}

// In-memory authority only. Capture requires the original, still-present
// private instruction and no journal. It has no deserialization path.
pub struct Prepared {
    intent: [u8; 32],
    manifest: Staged,
    package: [u8; 32],
}

pub fn prepare(root: &Path, expected_intent: &[u8]) -> io::Result<Prepared> {
    let manifest = pending_manifest(expected_intent).ok_or_else(unsafe_object)?;
    let owner = Owner::open(root)?;
    let volume = identified(&owner.profile.pin.dir.handle, true)?.volume_serial_number;
    let control = inspect(&owner.profile.pin, Role::Private, [INTENT, JOURNAL])?;
    if control[JOURNAL].is_some()
        || document(item(&control, INTENT)?, CONTROL_LIMIT)?.as_slice() != expected_intent
    {
        return Err(unsafe_object());
    }
    let package = Package::open(root, volume, manifest.keys().copied().collect(), true)?;
    let mut left = LIMIT;
    let package = package.identity(&owner, volume, Some(&manifest), &mut left)?;
    check_entries(&owner.profile.pin, &control, Role::Private)?;
    Ok(Prepared {
        intent: Sha256::digest(expected_intent).into(),
        manifest,
        package,
    })
}

impl Prepared {
    // Only the caller already committing this exact restore can use
    // its earlier in-memory selection. No record is written here.
    pub fn finish(self, root: &Path, expected_journal: &[u8]) -> io::Result<(String, [u8; 32])> {
        self.seal(root, expected_journal, false)
            .map(|(id, proof, _)| (id, proof))
    }

    // Only the committing core can hold these original private handles.
    // No derived proof is available until the authorized cleanup actually
    // reaches a supported intermediate state.
    pub fn finish_direct(
        self,
        root: &Path,
        expected_journal: &[u8],
    ) -> io::Result<(String, [u8; 32], Option<Direct>)> {
        self.seal(root, expected_journal, true)
    }

    fn seal(
        self,
        root: &Path,
        expected_journal: &[u8],
        direct: bool,
    ) -> io::Result<(String, [u8; 32], Option<Direct>)> {
        let owner = Owner::open(root)?;
        let volume = identified(&owner.profile.pin.dir.handle, true)?.volume_serial_number;
        let mut controls = inspect(
            &owner.profile.pin,
            Role::Private,
            [PROFILE_STATE, INTENT, JOURNAL]
                .into_iter()
                .chain(MEMBERS)
                .chain(SESSION)
                .chain(NOTES),
        )?;
        let mut first = Vec::new();
        guards::records(&owner.profile.pin, &controls, volume, &mut first)?;
        let state = document(item(&controls, PROFILE_STATE)?, STATE_LIMIT)?;
        let actual = document(item(&controls, JOURNAL)?, CONTROL_LIMIT)?;
        let intent = document(item(&controls, INTENT)?, CONTROL_LIMIT)?;
        let digest: [u8; 32] = Sha256::digest(intent.as_slice()).into();
        if actual.as_slice() != expected_journal || digest != self.intent {
            return Err(unsafe_object());
        }
        let plan = parse_closed(root, &state, &actual).ok_or_else(unsafe_object)?;
        let names = pending_primaries(&plan).ok_or_else(unsafe_object)?;
        if !names.iter().copied().eq(self.manifest.keys().copied()) {
            return Err(unsafe_object());
        }
        let package = Package::open(root, volume, names, true)?;
        let mut left = LIMIT;
        if self.package != package.identity(&owner, volume, None, &mut left)? {
            return Err(unsafe_object());
        }
        let outer = Outer::open(root, &owner)?.ok_or_else(unsafe_object)?;
        if outer.backups.proof.change || !candidates(&outer, &|| true)?.contains(&plan.id) {
            return Err(unsafe_object());
        }
        let rolling = Region::open(
            outer.path.join(ROLLING),
            MEMBERS.into_iter().chain(SESSION).chain(NOTES),
            volume,
        )?;
        let saved = Region::open(outer.path.join(format!("restore-{}", plan.id)), [], volume)?;
        let previous = Region::open(saved.path.join(PREVIOUS), MEMBERS, volume)?;
        let mut files = BTreeMap::new();
        for &n in plan.numbered.keys() {
            files.insert(n, numbered(&saved.folder, volume, n, Role::Private, false)?);
        }
        let groups = Original {
            owner: &owner,
            plan: &plan,
            active: &controls,
            outer: &outer,
            rolling: &rolling,
            saved: &saved,
            previous: &previous,
            numbered: &files,
        };
        let record = groups.signature(
            Sha256::digest(actual.as_slice()).into(),
            self.package,
            &mut left,
        )?;
        let mut final_check = Vec::new();
        guards::records(&owner.profile.pin, &controls, volume, &mut final_check)?;
        if first != final_check
            || self.package != package.identity(&owner, volume, Some(&self.manifest), &mut left)?
        {
            return Err(unsafe_object());
        }
        let id = plan.id.clone();
        // Leave at least 32 bounded scans for active and staged
        // primaries throughout the two possible transitions. Do not
        // change the original cleanup path for larger historical sets.
        let eligible = || -> Option<()> {
            if !direct || (self.manifest.len() != 1 && StagePrefix::from_plan(&plan, 1).is_none()) {
                return None;
            }
            let mut budget = LIMIT.checked_sub(32 * REMAINDER_LIMIT)?;
            for entry in files
                .values()
                .chain(rolling.entries.values().flatten())
                .chain(previous.entries.values().flatten())
            {
                budget = budget.checked_sub(size(&entry.file).ok()?)?;
            }
            Some(())
        };
        let handoff = if eligible().is_some() {
            // Release only the instruction. Its normal removal belongs
            // to the direct restore, not to the proof producer.
            controls.insert(INTENT, None);
            Some(Direct {
                path: root.to_owned(),
                profile: site(&owner)?,
                plan,
                controls,
                rolling,
                saved,
                previous,
                files,
                initial: self.package,
                manifest: self.manifest,
                package,
                commit: Sha256::digest(actual.as_slice()).into(),
                record,
            })
        } else {
            None
        };
        Ok((id, record, handoff))
    }
}
