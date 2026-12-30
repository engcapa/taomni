//! Offline ACL tightening for the fixed rolling Agent safety copy.
//! Keep the root, offline markers, all existing members and both parent
//! directories pinned. Never read payloads or enumerate other backups.
use super::*;
use crate::safety_copy::{Inventory, MEMBERS, State};
use std::collections::BTreeMap;

#[path = "windows_staged_archive.rs"]
mod staged_archive;
pub use staged_archive::pending_agent_restore;
pub use staged_archive::{
    inspect_previous_agents, inspect_restore_parents, list_previous_agents_offline,
    list_restore_parents_offline, review_closed_agent_member, review_committed_agent_member,
    review_previous_agent_acl, review_published_agent_member, review_replaced_agent_member,
    review_restore_parent_acl, review_rotating_agent_member, review_staged_archive_acl,
    review_uncommitted_agent_member, staged_archive_needs_review,
};

const BACKUPS: &str = "backups";
const ROLLING: &str = "pre_restore_safety_copy";
const STAGED: &str = ".pending_restore";
const DESKTOP: [&str; 3] = ["taomni.db", "notes.db", "vault.db"];
const WRITER: &str = "orchestration.writer.lock";
const PROFILE_USE: &str = ".profile-use.lock";
const INTENT: &str = "restore_intent.json";
const JOURNAL: &str = "restore_journal.json";

#[derive(Clone, Copy, PartialEq)]
enum Role {
    Marker,
    Private,
    Target,
}

#[derive(PartialEq)]
struct Evidence {
    object: Vec<u8>,
    acl: Vec<u8>,
    change: bool,
}

impl Evidence {
    fn read(id: &LogonIdentity, file: &File, dir: bool, role: Role) -> io::Result<Self> {
        let mut object = Vec::new();
        append_identity(&mut object, file_info(file, dir)?);
        let acl = id.safety_evidence(file.as_handle())?;
        let change = role != Role::Marker && !id.verify_sqlite_acl(file.as_handle(), dir);
        if change {
            if role != Role::Target {
                return Err(unsafe_object());
            }
            if dir {
                id.legacy_directory_acl(file.as_handle())?;
            } else {
                id.legacy_read_acl(file.as_handle())?;
            }
        }
        Ok(Self {
            object,
            acl,
            change,
        })
    }

    fn state(&self) -> State {
        if self.change {
            State::SharedRead
        } else {
            State::Private
        }
    }

    fn append(&self, output: &mut Vec<u8>) {
        output.push(u8::from(self.change));
        output.extend_from_slice(&self.object);
        output.extend_from_slice(&(self.acl.len() as u64).to_le_bytes());
        output.extend_from_slice(&self.acl);
    }

    fn verify(&self, id: &LogonIdentity, file: &File, dir: bool, role: Role) -> io::Result<()> {
        if &Self::read(id, file, dir, role)? != self {
            return Err(unsafe_object());
        }
        Ok(())
    }

    fn protect(
        &mut self,
        id: &LogonIdentity,
        file: &File,
        dir: bool,
        sd: &Descriptor,
    ) -> io::Result<()> {
        self.verify(id, file, dir, Role::Target)?;
        if !self.change {
            return Ok(());
        }
        apply_dacl(file, sd)?;
        let after = Self::read(id, file, dir, Role::Private)?;
        let exact = if dir {
            id.exact_sqlite_directory(file.as_handle())
        } else {
            id.verify_private_file_dacl(file.as_handle())
        };
        if !exact || after.object != self.object {
            return Err(unsafe_object());
        }
        *self = after;
        Ok(())
    }
}

struct Folder {
    pin: Root,
    role: Role,
    proof: Evidence,
    write: Option<File>,
}

fn present(path: &Path) -> io::Result<bool> {
    match path.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

impl Folder {
    fn open(path: &Path, role: Role) -> io::Result<Self> {
        Self::pin(path, role, true)
    }

    fn pin(path: &Path, role: Role, allow_dacl: bool) -> io::Result<Self> {
        let pin = Root::pin(path, false)?;
        let proof = Evidence::read(&pin.dir.identity, &pin.dir.handle, true, role)?;
        let write = if allow_dacl && proof.change {
            let file = OpenOptions::new()
                .access_mode(READ | WRITE_DAC | 0x20)
                .share_mode(SHARE_READ | SHARE_WRITE)
                .custom_flags(DIRECTORY_HANDLE_FLAGS)
                .open(path)?;
            proof.verify(&pin.dir.identity, &file, true, role)?;
            Some(file)
        } else {
            None
        };
        Ok(Self {
            pin,
            role,
            proof,
            write,
        })
    }

    fn existing(path: &Path, role: Role) -> io::Result<Option<Self>> {
        present(path)?.then(|| Self::open(path, role)).transpose()
    }

    fn verify(&self, id: &LogonIdentity) -> io::Result<()> {
        if id != &self.pin.dir.identity {
            return Err(unsafe_object());
        }
        self.pin.verify_container()?;
        self.proof
            .verify(id, &self.pin.dir.handle, true, self.role)?;
        if let Some(file) = &self.write {
            self.proof.verify(id, file, true, self.role)?;
        }
        Ok(())
    }

    fn protect(&mut self, sd: &Descriptor) -> io::Result<()> {
        if self.role != Role::Target {
            return Err(unsafe_object());
        }
        if self.proof.change {
            let file = self.write.as_ref().ok_or_else(unsafe_object)?;
            self.proof.protect(&self.pin.dir.identity, file, true, sd)?;
            self.pin.dir.protected = true;
        }
        self.pin.verify()
    }
}

struct Entry {
    file: File,
    proof: Evidence,
}

type Entries = BTreeMap<&'static str, Option<Entry>>;

fn open(root: &Root, name: &str, role: Role) -> io::Result<Option<Entry>> {
    let access = READ | if role == Role::Target { WRITE_DAC } else { 0 };
    let file = match root.dir.open_child(name, access, 0, OPEN, None) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let proof = Evidence::read(&root.dir.identity, &file, false, role)?;
    Ok(Some(Entry { file, proof }))
}

fn inspect(
    root: &Root,
    role: Role,
    names: impl IntoIterator<Item = &'static str>,
) -> io::Result<Entries> {
    names
        .into_iter()
        .map(|name| Ok((name, open(root, name, role)?)))
        .collect()
}

fn check_entries(root: &Root, rows: &Entries, role: Role) -> io::Result<()> {
    for (name, item) in rows {
        if let Some(entry) = item {
            entry
                .proof
                .verify(&root.dir.identity, &entry.file, false, role)?;
        } else if open(root, name, role)?.is_some() {
            // Absence belongs to the review too. Never ignore a newly
            // created WAL, restore journal or ownership marker.
            return Err(unsafe_object());
        }
    }
    Ok(())
}

fn append_entry(bytes: &mut Vec<u8>, name: &str, evidence: Option<&Evidence>) {
    bytes.extend_from_slice(name.as_bytes());
    bytes.push(0);
    bytes.push(u8::from(evidence.is_some()));
    if let Some(info) = evidence {
        info.append(bytes);
    }
}

struct Review<'a> {
    path: &'a Path,
    profile: Folder,
    markers: Entries,
    live: Entries,
    staged: Option<Folder>,
    backups: Option<Folder>,
    rolling: Option<Folder>,
    copies: Entries,
}

impl<'a> Review<'a> {
    fn pin(path: &'a Path) -> io::Result<Self> {
        if path.parent().and_then(Path::parent).is_none() {
            return Err(unsafe_object());
        }
        let profile = Folder::open(path, Role::Private)?;
        // An exclusive handle to an existing profile-use lock prevents
        // cooperating desktop or restore processes opening this profile.
        // Older layouts use the Agent writer lock. Never create either.
        let markers = inspect(
            &profile.pin,
            Role::Marker,
            DESKTOP.into_iter().chain([
                PROFILE_USE,
                ".mobile-mode.lock",
                ".backup-operation.lock",
                INTENT,
                JOURNAL,
            ]),
        )?;
        if markers[JOURNAL].is_some() {
            return Err(unsafe_object());
        }
        let live = inspect(&profile.pin, Role::Private, PROFILE_FILES)?;
        let staged = Folder::existing(&path.join(STAGED), Role::Marker)?;
        let base = path.join(BACKUPS);
        let backups = Folder::existing(&base, Role::Target)?;
        let rolling = if backups.is_some() {
            Folder::existing(&base.join(ROLLING), Role::Target)?
        } else {
            None
        };
        let copies = match &rolling {
            Some(directory) => inspect(&directory.pin, Role::Target, MEMBERS)?,
            None => Entries::new(),
        };
        Ok(Self {
            path,
            profile,
            markers,
            live,
            staged,
            backups,
            rolling,
            copies,
        })
    }

    fn plan(&self) -> io::Result<SafetyCopyReview> {
        let status = |folder: &Option<Folder>| {
            folder
                .as_ref()
                .map_or(State::Missing, |item| item.proof.state())
        };
        Inventory {
            desktop: DESKTOP.map(|name| self.markers[name].is_some()),
            profile_use: self.markers[PROFILE_USE].is_some(),
            writer: self.live[WRITER].is_some(),
            live: MEMBERS.map(|name| self.live[name].is_some()),
            journal: self.markers[JOURNAL].is_some(),
            intent: self.markers[INTENT].is_some(),
            staged: self.staged.is_some(),
            backups: status(&self.backups),
            rolling: status(&self.rolling),
            members: MEMBERS.map(|name| {
                self.copies
                    .get(name)
                    .and_then(Option::as_ref)
                    .map_or(State::Missing, |e| e.proof.state())
            }),
        }
        .plan()
        .ok_or_else(unsafe_object)
    }

    fn snapshot(&self) -> Vec<u8> {
        let mut bytes = b"taomni.agent.rolling-safety.v1\0".to_vec();
        append_entry(&mut bytes, ".", Some(&self.profile.proof));
        for (name, folder) in [
            (STAGED, &self.staged),
            (BACKUPS, &self.backups),
            (ROLLING, &self.rolling),
        ] {
            append_entry(&mut bytes, name, folder.as_ref().map(|f| &f.proof));
        }
        for tree in [&self.markers, &self.live, &self.copies] {
            bytes.extend_from_slice(&(tree.len() as u64).to_le_bytes());
            for (name, entry) in tree {
                append_entry(&mut bytes, name, entry.as_ref().map(|e| &e.proof));
            }
        }
        bytes
    }

    fn check_folder(id: &LogonIdentity, folder: &Option<Folder>, path: &Path) -> io::Result<()> {
        match folder {
            Some(folder) => folder.verify(id),
            None if present(path)? => Err(unsafe_object()),
            None => Ok(()),
        }
    }

    fn check(&self) -> io::Result<()> {
        let id = LogonIdentity::current()?;
        self.profile.verify(&id)?;
        check_entries(&self.profile.pin, &self.markers, Role::Marker)?;
        check_entries(&self.profile.pin, &self.live, Role::Private)?;
        Self::check_folder(&id, &self.staged, &self.path.join(STAGED))?;
        let base = self.path.join(BACKUPS);
        Self::check_folder(&id, &self.backups, &base)?;
        if self.backups.is_some() {
            Self::check_folder(&id, &self.rolling, &base.join(ROLLING))?;
        }
        if let Some(rolling) = &self.rolling {
            check_entries(&rolling.pin, &self.copies, Role::Target)?;
        }
        Ok(())
    }

    fn apply(&mut self, plan: &SafetyCopyReview) -> io::Result<()> {
        let id = &self.profile.pin.dir.identity;
        let file_sd = Descriptor::from_sddl(&id.private_file_sddl())?;
        let folder_sd = Descriptor::from_sddl(&id.sqlite_directory_sddl())?;
        for name in &plan.change_files {
            self.check()?;
            let entry = self
                .copies
                .get_mut(*name)
                .and_then(Option::as_mut)
                .ok_or_else(unsafe_object)?;
            entry.proof.protect(id, &entry.file, false, &file_sd)?;
        }
        self.check()?;
        if let Some(rolling) = &mut self.rolling {
            rolling.protect(&folder_sd)?;
        }
        self.check()?;
        if let Some(backups) = &mut self.backups {
            backups.protect(&folder_sd)?;
        }
        self.check()?;
        if self.plan()?.changes() {
            return Err(unsafe_object());
        }
        Ok(())
    }
}

/// The callback receives a local-only snapshot which includes SID and
/// ACL bytes. Return only its scoped digest to the user. On an error after
/// confirming, re-preview the exact objects. Never restore broader ACLs.
pub fn review_safety_copy_acl(
    profile: &Path,
    confirm: impl FnOnce(SafetyCopyReview, &[u8]) -> bool,
) -> io::Result<bool> {
    let mut review = Review::pin(profile)?;
    let plan = review.plan()?;
    review.check()?;
    if !confirm(plan.clone(), &review.snapshot()) || !plan.changes() {
        return Ok(false);
    }
    review.apply(&plan)?;
    Ok(true)
}
