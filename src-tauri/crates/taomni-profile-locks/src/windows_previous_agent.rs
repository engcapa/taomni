//! Review a historical Agent family without opening a database or
//! following a path from the archive, a journal or the caller. Both
//! containers and unlabelled numeric rollback files are outside the
//! previous-copy permission scope. The separate parent mode below can
//! only protect the enclosing directory after verifying the whole set.
use super::*;
use crate::previous_agent::{Family, Names, PreviousCopies, PreviousCopy, Selection, valid_id};
use crate::restore_parent::PREVIOUS;

#[path = "windows_restore_parent.rs"]
mod parent;
pub use parent::pending_agent_restore;
pub use parent::{
    inspect_restore_parents, list_restore_parents_offline, review_closed_agent_member,
    review_committed_agent_member, review_published_agent_member, review_replaced_agent_member,
    review_restore_parent_acl, review_rotating_agent_member, review_uncommitted_agent_member,
};

// FILE_BASIC_INFO also records metadata-only changes. Returning to the
// same ACL and restoring LastWriteTime must not revive an old review.
// These values cannot establish the trust history of a legacy source.
#[repr(C)]
struct FileBasicInfo {
    _created: i64,
    _accessed: i64,
    _written: i64,
    changed: i64,
    _attributes: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetFileInformationByHandleEx(
        handle: RawHandle,
        class: i32,
        info: *mut c_void,
        bytes: u32,
    ) -> i32;
}

fn stamp(bytes: &mut Vec<u8>, file: &File) -> io::Result<()> {
    const FILE_BASIC_INFO: i32 = 0;
    let mut info = std::mem::MaybeUninit::<FileBasicInfo>::uninit();
    // SAFETY: the live handle and correctly sized destination are valid
    // throughout this synchronous FileBasicInfo request.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FILE_BASIC_INFO,
            info.as_mut_ptr().cast(),
            size_of::<FileBasicInfo>() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the complete basic information was returned successfully.
    let time = unsafe { info.assume_init() }.changed;
    if time <= 0 {
        return Err(unsafe_object());
    }
    bytes.extend_from_slice(&time.to_le_bytes());
    Ok(())
}

const DOMAIN: &[u8] = b"taomni.agent.previous-agent.v1\0";

fn folder(path: &Path, write: bool, expected: &str, volume: u32) -> io::Result<Folder> {
    let pinned = Folder::pin(path, Role::Target, write)?;
    same_volume(&pinned, expected, volume)?;
    Ok(pinned)
}

fn same_volume(folder: &Folder, expected: &str, volume: u32) -> io::Result<()> {
    if named(&folder.pin.dir.handle, true, expected)?.volume_serial_number != volume {
        return Err(unsafe_object());
    }
    Ok(())
}

struct Outer {
    path: PathBuf,
    backups: Folder,
    volume: u32,
}

impl Outer {
    fn open(profile: &Path, owner: &Owner) -> io::Result<Option<Self>> {
        owner.check()?;
        let volume = identified(&owner.profile.pin.dir.handle, true)?.volume_serial_number;
        let path = profile.join(BACKUPS);
        if !present(&path)? {
            return Ok(None);
        }
        let backups = folder(&path, false, BACKUPS, volume)?;
        let outer = Self {
            backups,
            path,
            volume,
        };
        outer.check(owner)?;
        Ok(Some(outer))
    }
    fn check(&self, owner: &Owner) -> io::Result<()> {
        owner.check()?;
        self.backups.verify(&owner.profile.pin.dir.identity)?;
        same_volume(&self.backups, BACKUPS, self.volume)
    }
    fn names(&self, current: &impl Fn() -> bool) -> io::Result<Names> {
        let mut names = Names::default();
        for (i, e) in std::fs::read_dir(&self.path)?.enumerate() {
            if i % 32 == 0 && !current() {
                return Err(unsafe_object());
            }
            names
                .collect(e?.file_name().to_str())
                .ok_or_else(unsafe_object)?;
        }
        Ok(names)
    }
}

struct Target {
    id: String,
    restore_name: String,
    path: PathBuf,
    restore: Folder,
    archive: Folder,
    members: Entries,
}

// Unknown members, case aliases, suffix tricks, directories, hard links
// and reparse points can never be covered by a review of four fixed names.
fn members(path: &Path) -> io::Result<[bool; 4]> {
    let mut seen = [false; 4];
    for item in std::fs::read_dir(path)? {
        let name = item?.file_name();
        let index = MEMBERS
            .iter()
            .position(|n| name.as_os_str() == OsStr::new(n))
            .ok_or_else(unsafe_object)?;
        if std::mem::replace(&mut seen[index], true) {
            return Err(unsafe_object());
        }
    }
    Ok(seen)
}

impl Target {
    fn open(outer: &Outer, id: &str, write: bool) -> io::Result<Option<Self>> {
        if !valid_id(id) {
            return Err(unsafe_object());
        }
        let restore_name = format!("restore-{id}");
        let path = outer.path.join(&restore_name);
        // This folder also contains rollback objects owned by other
        // stores. Never request WRITE_DAC on it or open those objects.
        let restore = folder(&path, false, &restore_name, outer.volume)?;
        let path = path.join(PREVIOUS);
        if !present(&path)? {
            return Ok(None);
        }
        let archive = folder(&path, write, PREVIOUS, outer.volume)?;
        let mut entries = Entries::new();
        let dir = &archive.pin.dir;
        for (name, exists) in MEMBERS.into_iter().zip(members(&path)?) {
            let item = if exists {
                let access = READ | if write { WRITE_DAC } else { 0 };
                let file = dir.open_child(name, access, 0, OPEN, None)?;
                let proof = Evidence::read(&dir.identity, &file, false, Role::Target)?;
                Some(Entry { file, proof })
            } else {
                None
            };
            entries.insert(name, item);
        }
        Ok(Some(Self {
            id: id.to_owned(),
            restore_name,
            path,
            restore,
            archive,
            members: entries,
        }))
    }

    fn inspect(&self, outer: &Outer, owner: &Owner) -> io::Result<Selection> {
        outer.check(owner)?;
        let identity = &owner.profile.pin.dir.identity;
        self.restore.verify(identity)?;
        self.archive.verify(identity)?;
        same_volume(&self.restore, &self.restore_name, outer.volume)?;
        same_volume(&self.archive, PREVIOUS, outer.volume)?;
        let files = members(&self.path)?;
        let mut family = Family {
            backups: outer.backups.proof.state(),
            restore: self.restore.proof.state(),
            previous: self.archive.proof.state(),
            files: [State::Missing; 4],
            bytes: 0,
        };
        for (i, name) in MEMBERS.into_iter().enumerate() {
            let item = &self.members[name];
            if files[i] != item.is_some() {
                return Err(unsafe_object());
            }
            if let Some(entry) = item {
                let info = named(&entry.file, false, name)?;
                if info.volume_serial_number != outer.volume {
                    return Err(unsafe_object());
                }
                entry
                    .proof
                    .verify(identity, &entry.file, false, Role::Target)?;
                family.files[i] = entry.proof.state();
                if i == 0 {
                    family.bytes =
                        (u64::from(info.file_size_high) << 32) | u64::from(info.file_size_low);
                }
            }
        }
        family.prepare(&self.id).ok_or_else(unsafe_object)
    }

    fn plan(&self, outer: &Outer, guard: &Offline) -> io::Result<PreviousCopy> {
        guard.check()?;
        let Selection::Present(target) = self.inspect(outer, &guard.owner)? else {
            return Err(unsafe_object());
        };
        Ok(target)
    }

    fn snapshot(&self, outer: &Outer, guard: &Offline) -> io::Result<Vec<u8>> {
        let mut bytes = guard.snapshot_header(DOMAIN);
        append_entry(&mut bytes, BACKUPS, Some(&outer.backups.proof));
        append_entry(&mut bytes, &self.restore_name, Some(&self.restore.proof));
        append_entry(&mut bytes, PREVIOUS, Some(&self.archive.proof));
        for (name, entry) in &self.members {
            append_entry(&mut bytes, name, entry.as_ref().map(|v| &v.proof));
        }
        for dir in [
            &guard.owner.profile,
            &outer.backups,
            &self.restore,
            &self.archive,
        ] {
            stamp(&mut bytes, &dir.pin.dir.handle)?;
        }
        for entries in [&guard.markers, &guard.private, &self.members] {
            for item in entries.values().flatten() {
                stamp(&mut bytes, &item.file)?;
            }
        }
        Ok(bytes)
    }

    fn apply(
        &mut self,
        outer: &Outer,
        guard: &Offline,
        plan: &PreviousCopy,
    ) -> io::Result<PreviousCopy> {
        let id = &guard.owner.profile.pin.dir.identity;
        let file_sd = Descriptor::from_sddl(&id.private_file_sddl())?;
        let dir_sd = Descriptor::from_sddl(&id.sqlite_directory_sddl())?;
        // Pin the full membership and recheck all authority before each
        // step. An interrupted operation must never re-enable sharing.
        for name in &plan.change_files {
            self.plan(outer, guard)?;
            let member = self
                .members
                .get_mut(*name)
                .and_then(Option::as_mut)
                .ok_or_else(unsafe_object)?;
            member.proof.protect(id, &member.file, false, &file_sd)?;
        }
        self.plan(outer, guard)?;
        if plan.change_directory {
            self.archive.protect(&dir_sd)?;
        }
        let current = self.plan(outer, guard)?;
        if current.changes()
            || current.files != plan.files
            || current.id != plan.id
            || current.database_bytes != plan.database_bytes
            || current.outer_read_shared != plan.outer_read_shared
        {
            return Err(unsafe_object());
        }
        Ok(current)
    }
}

fn inventory(
    profile: &Path,
    owner: &Owner,
    current: impl Fn() -> bool,
) -> io::Result<PreviousCopies> {
    if !current() {
        return Err(unsafe_object());
    }
    let Some(outer) = Outer::open(profile, owner)? else {
        owner.check()?;
        if !current() || present(&profile.join(BACKUPS))? {
            return Err(unsafe_object());
        }
        return Ok(PreviousCopies::default());
    };
    let names = outer.names(&current)?;
    let mut output = PreviousCopies {
        blocked: names.invalid,
        ..Default::default()
    };
    for id in &names.ids {
        if !current() {
            return Err(unsafe_object());
        }
        let status = Target::open(&outer, id, false)
            .and_then(|family| family.map(|f| f.inspect(&outer, owner)).transpose());
        match status {
            Ok(Some(Selection::Present(view))) => output.copies.push(view),
            Ok(Some(Selection::Empty)) => output.empty += 1,
            // A restore with no Agent archive has no previous-agent.
            Ok(None) => {}
            Err(_) => output.blocked += 1,
        }
    }
    if !current() || names != outer.names(&current)? {
        return Err(unsafe_object());
    }
    outer.check(owner)?;
    Ok(output)
}

/// Current, main-window display only. No offline proof or consent can
/// be derived from this metadata. No handle in this path has WRITE_DAC.
pub fn inspect_previous_agents(
    profile: &Path,
    current: impl Fn() -> bool,
) -> io::Result<PreviousCopies> {
    if !current() {
        return Err(unsafe_object());
    }
    let owner = Owner::open(profile)?;
    // The profile is live, so do not take the desktop's database
    // locks. An existing backup-operation marker is opened exclusively.
    // Do not create one as a side effect of an inventory.
    let root = &owner.profile.pin;
    let locks = inspect(root, Role::Marker, [".backup-operation.lock", JOURNAL])?;
    if locks[JOURNAL].is_some() {
        return Err(unsafe_object());
    }
    check_names(&locks)?;
    let guard = || current() && check_entries(root, &locks, Role::Marker).is_ok();
    let list = inventory(profile, &owner, guard)?;
    if !guard() {
        return Err(unsafe_object());
    }
    Ok(list)
}

/// Listing is never an approval and never opens numeric rollback data.
pub fn list_previous_agents_offline(profile: &Path) -> io::Result<PreviousCopies> {
    let guard = Offline::open(profile)?;
    let result = inventory(profile, &guard.owner, || guard.check().is_ok())?;
    guard.check()?;
    Ok(result)
}

/// No user-supplied path is accepted below the verified profile. Only
/// the local companion sees the ACL snapshot. This grants no restore right.
pub fn review_previous_agent_acl(
    profile: &Path,
    id: &str,
    request_change: bool,
    confirm: impl FnOnce(&PreviousCopy, &[u8]) -> bool,
) -> io::Result<Option<PreviousCopy>> {
    if !valid_id(id) {
        return Err(unsafe_object());
    }
    let offline = Offline::open(profile)?;
    let outer = Outer::open(profile, &offline.owner)?.ok_or_else(unsafe_object)?;
    let mut target = Target::open(&outer, id, request_change)?.ok_or_else(unsafe_object)?;
    let plan = target.plan(&outer, &offline)?;
    let proof = target.snapshot(&outer, &offline)?;
    if !confirm(&plan, &proof) || !request_change || !plan.changes() {
        return Ok(None);
    }
    if plan != target.plan(&outer, &offline)? || proof != target.snapshot(&outer, &offline)? {
        return Err(unsafe_object());
    }
    target.apply(&outer, &offline, &plan).map(Some)
}
