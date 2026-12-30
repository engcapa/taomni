//! One independently authorized ACL decision. No extraction, intent
//! publication, journal repair, database connection or payload reads.
use super::*;
use crate::staged_archive::{DATABASE, Profile, Staged, StagedArchiveReview};

#[path = "windows_previous_agent.rs"]
mod previous;
pub use previous::pending_agent_restore;
pub use previous::{
    inspect_previous_agents, inspect_restore_parents, list_previous_agents_offline,
    list_restore_parents_offline, review_closed_agent_member, review_committed_agent_member,
    review_previous_agent_acl, review_published_agent_member, review_replaced_agent_member,
    review_restore_parent_acl, review_rotating_agent_member, review_uncommitted_agent_member,
};

const DATABASES: &str = "databases";

fn identified(file: &File, dir: bool) -> io::Result<FileInformation> {
    let info = file_info(file, dir)?;
    if (info.index_high, info.index_low) == (0, 0) {
        return Err(unsafe_object());
    }
    Ok(info)
}

// Reject case aliases and short-name matches for every fixed child.
fn named(file: &File, dir: bool, expected: &str) -> io::Result<FileInformation> {
    let info = identified(file, dir)?;
    if local_drive(file)?.file_name() != Some(OsStr::new(expected)) {
        return Err(unsafe_object());
    }
    Ok(info)
}

struct Owner {
    profile: Folder,
    volume: File,
    ancestors: Vec<u8>,
}

impl Owner {
    fn open(path: &Path) -> io::Result<Self> {
        if path.parent().and_then(Path::parent).is_none() {
            return Err(unsafe_object());
        }
        let profile = Folder::open(path, Role::Private)?;
        let volume = open_directory(path.ancestors().last().ok_or_else(unsafe_object)?, false)?;
        let mut owner = Self {
            profile,
            volume,
            ancestors: Vec::new(),
        };
        owner.ancestors = owner.chain()?;
        owner.check()?;
        Ok(owner)
    }

    fn chain(&self) -> io::Result<Vec<u8>> {
        let root = &self.profile.pin;
        let profile = identified(&root.dir.handle, true)?;
        let mut bytes = Vec::new();
        // A protected child ACL does not prevent DELETE_CHILD on a
        // replaceable ancestor. Verify all of them, even above the first
        // protected directory. Root::pin already holds the full chain.
        for file in std::iter::once(&self.volume).chain(root._parents.iter()) {
            let info = identified(file, true)?;
            if info.volume_serial_number != profile.volume_serial_number {
                return Err(unsafe_object());
            }
            // A sibling write should not revoke approval. Bind creation
            // and object identity, not unrelated directory timestamps.
            for field in [
                info.volume_serial_number,
                info.index_high,
                info.index_low,
                info.creation_time[0],
                info.creation_time[1],
            ] {
                bytes.extend_from_slice(&field.to_le_bytes());
            }
            let acl = root.dir.identity.staging_ancestor(file.as_handle())?;
            bytes.extend_from_slice(&(acl.len() as u64).to_le_bytes());
            bytes.extend_from_slice(&acl);
        }
        Ok(bytes)
    }

    fn check(&self) -> io::Result<()> {
        self.profile.verify(&LogonIdentity::current()?)?;
        if self.ancestors != self.chain()? {
            return Err(unsafe_object());
        }
        Ok(())
    }
}

struct Branch {
    pending: Folder,
    databases: Folder,
    database: Entry,
}

impl Branch {
    fn open(path: &Path, offline: bool) -> io::Result<Self> {
        let stage = path.join(STAGED);
        let pending = Folder::pin(&stage, Role::Target, offline)?;
        named(&pending.pin.dir.handle, true, STAGED)?;
        let databases = Folder::pin(&stage.join(DATABASES), Role::Target, offline)?;
        named(&databases.pin.dir.handle, true, DATABASES)?;
        let root = &databases.pin.dir;
        let access = READ | if offline { WRITE_DAC } else { 0 };
        let file = root.open_child(DATABASE, access, 0, OPEN, None)?;
        let proof = Evidence::read(&root.identity, &file, false, Role::Target)?;
        let database = Entry { file, proof };
        Ok(Self {
            pending,
            databases,
            database,
        })
    }

    fn verify(&self, owner: &Owner) -> io::Result<Staged> {
        owner.check()?;
        let root = &owner.profile.pin.dir;
        self.pending.verify(&root.identity)?;
        self.databases.verify(&root.identity)?;
        self.database
            .proof
            .verify(&root.identity, &self.database.file, false, Role::Target)?;
        let volume = identified(&root.handle, true)?.volume_serial_number;
        let file = named(&self.database.file, false, DATABASE)?;
        if named(&self.pending.pin.dir.handle, true, STAGED)?.volume_serial_number != volume
            || named(&self.databases.pin.dir.handle, true, DATABASES)?.volume_serial_number
                != volume
            || file.volume_serial_number != volume
        {
            return Err(unsafe_object());
        }
        let mut sidecars = [false; 3];
        for (flag, name) in sidecars.iter_mut().zip(&MEMBERS[1..]) {
            *flag = open(&self.databases.pin, name, Role::Private)?.is_some();
        }
        Ok(Staged {
            pending: self.pending.proof.state(),
            databases: self.databases.proof.state(),
            file: self.database.proof.state(),
            sidecars,
            bytes: (u64::from(file.file_size_high) << 32) | u64::from(file.file_size_low),
        })
    }
}

fn check_names(entries: &Entries) -> io::Result<()> {
    for (name, item) in entries {
        if let Some(entry) = item {
            named(&entry.file, false, name)?;
        }
    }
    Ok(())
}

struct Offline {
    owner: Owner,
    markers: Entries,
    private: Entries,
}

impl Offline {
    fn open(path: &Path) -> io::Result<Self> {
        let owner = Owner::open(path)?;
        let root = &owner.profile.pin;
        // Pin existing desktop and profile locks exclusively. The
        // command cannot create missing markers or join a running app.
        let markers = inspect(
            root,
            Role::Marker,
            DESKTOP
                .into_iter()
                .chain([".mobile-mode.lock", ".backup-operation.lock", JOURNAL]),
        )?;
        let private = inspect(
            root,
            Role::Private,
            PROFILE_FILES
                .into_iter()
                .chain([PROFILE_USE, ".profile-state.json", INTENT]),
        )?;
        let pinned = Self {
            owner,
            markers,
            private,
        };
        pinned.check()?;
        Ok(pinned)
    }

    fn check(&self) -> io::Result<Profile> {
        self.owner.check()?;
        let root = &self.owner.profile.pin;
        check_entries(root, &self.markers, Role::Marker)?;
        check_entries(root, &self.private, Role::Private)?;
        check_names(&self.markers)?;
        check_names(&self.private)?;
        let state = Profile {
            desktop: DESKTOP.map(|name| self.markers[name].is_some()),
            profile_use: self.private[PROFILE_USE].is_some(),
            writer: self.private[WRITER].is_some(),
            live: MEMBERS.map(|name| self.private[name].is_some()),
            journal: self.markers[JOURNAL].is_some(),
            intent: self.private[INTENT].is_some(),
        };
        if !state.safe() {
            return Err(unsafe_object());
        }
        Ok(state)
    }

    fn snapshot_header(&self, domain: &[u8]) -> Vec<u8> {
        let mut bytes = domain.to_vec();
        append_entry(&mut bytes, ".", Some(&self.owner.profile.proof));
        bytes.extend_from_slice(&(self.owner.ancestors.len() as u64).to_le_bytes());
        bytes.extend_from_slice(&self.owner.ancestors);
        for rows in [&self.markers, &self.private] {
            bytes.extend_from_slice(&(rows.len() as u64).to_le_bytes());
            for (name, item) in rows {
                append_entry(&mut bytes, name, item.as_ref().map(|entry| &entry.proof));
            }
        }
        bytes
    }

    fn snapshot(&self, branch: &Branch) -> Vec<u8> {
        let mut bytes = self.snapshot_header(b"taomni.agent.staged-archive.v1\0");
        append_entry(&mut bytes, STAGED, Some(&branch.pending.proof));
        append_entry(&mut bytes, DATABASES, Some(&branch.databases.proof));
        append_entry(&mut bytes, DATABASE, Some(&branch.database.proof));
        for name in &MEMBERS[1..] {
            append_entry(&mut bytes, name, None);
        }
        bytes
    }

    fn plan(&self, target: &Branch) -> io::Result<StagedArchiveReview> {
        let profile = self.check()?;
        target
            .verify(&self.owner)?
            .plan(profile)
            .ok_or_else(unsafe_object)
    }

    fn apply(&self, target: &mut Branch) -> io::Result<()> {
        let id = &self.owner.profile.pin.dir.identity;
        let file_sd = Descriptor::from_sddl(&id.private_file_sddl())?;
        let directory_sd = Descriptor::from_sddl(&id.sqlite_directory_sddl())?;
        // A failed write can leave a narrower ACL. Never undo a
        // protection or infer consent for the remaining objects.
        self.plan(target)?;
        target
            .database
            .proof
            .protect(id, &target.database.file, false, &file_sd)?;
        self.plan(target)?;
        target.databases.protect(&directory_sd)?;
        self.plan(target)?;
        target.pending.protect(&directory_sd)?;
        if self.plan(target)?.changes() {
            return Err(unsafe_object());
        }
        Ok(())
    }
}

/// Preview and explicitly approve one exact offline selection. The
/// evidence contains local account and ACL material. Only a scoped digest
/// may leave the calling process. Never print the raw evidence.
pub fn review_staged_archive_acl(
    profile: &Path,
    confirm: impl FnOnce(StagedArchiveReview, &[u8]) -> bool,
) -> io::Result<bool> {
    let offline = Offline::open(profile)?;
    let mut branch = Branch::open(profile, true)?;
    let plan = offline.plan(&branch)?;
    let snapshot = offline.snapshot(&branch);
    if !confirm(plan.clone(), &snapshot) || !plan.changes() {
        return Ok(false);
    }
    if offline.plan(&branch)? != plan || offline.snapshot(&branch) != snapshot {
        return Err(unsafe_object());
    }
    offline.apply(&mut branch)?;
    Ok(true)
}

/// Read-only preflight for the desktop error message. This path never
/// requests WRITE_DAC or supplies any bytes usable as an offline approval.
pub fn staged_archive_needs_review(
    profile: &Path,
    expected: u64,
    staged_intent: bool,
) -> io::Result<bool> {
    let owner = Owner::open(profile)?;
    let root = &owner.profile.pin;
    let guard = open(root, INTENT, Role::Private)?;
    if guard.is_some() != staged_intent || open(root, JOURNAL, Role::Marker)?.is_some() {
        return Err(unsafe_object());
    }
    if let Some(entry) = guard.as_ref() {
        named(&entry.file, false, INTENT)?;
    }
    let branch = Branch::open(profile, false)?;
    let state = branch.verify(&owner)?;
    if open(root, JOURNAL, Role::Marker)?.is_some()
        || !staged_intent && open(root, INTENT, Role::Private)?.is_some()
    {
        return Err(unsafe_object());
    }
    Ok(state.needs_review(expected))
}
