//! Independent review of one historical restore container. Its previous
//! family and numbered rollback siblings are immutable guards. The only
//! writable security handle is opened after a separate exact confirmation.
use super::*;
use crate::restore_parent::{Candidates, Members, RestoreParent, RestoreParents, prepare};
use std::collections::{BTreeMap, BTreeSet};

#[path = "windows_journal_member.rs"]
mod journal;
pub use journal::pending_agent_restore;
pub use journal::{
    review_closed_agent_member, review_committed_agent_member, review_published_agent_member,
    review_replaced_agent_member, review_rotating_agent_member, review_uncommitted_agent_member,
};

const DOMAIN: &[u8] = b"taomni.agent.restore-parent.v1\0";
const OPERATION: &str = ".backup-operation.lock";

fn candidates(outer: &Outer, current: &impl Fn() -> bool) -> io::Result<Candidates> {
    let mut result = Candidates::default();
    for (i, entry) in std::fs::read_dir(&outer.path)?.enumerate() {
        if i % 32 == 0 && !current() {
            return Err(unsafe_object());
        }
        result
            .add(entry?.file_name().to_str())
            .ok_or_else(unsafe_object)?;
    }
    Ok(result)
}

fn directory(target: &Target) -> io::Result<&Path> {
    target.path.parent().ok_or_else(unsafe_object)
}

fn scope(target: &Target, current: &impl Fn() -> bool) -> io::Result<BTreeSet<u32>> {
    let mut entries = Members::default();
    for (index, item) in std::fs::read_dir(directory(target)?)?.enumerate() {
        if index % 16 == 0 && !current() {
            return Err(unsafe_object());
        }
        let name = item?.file_name();
        entries
            .add(name.to_str().ok_or_else(unsafe_object)?)
            .ok_or_else(unsafe_object)?;
    }
    entries.finish().ok_or_else(unsafe_object)
}

struct Container {
    target: Target,
    siblings: BTreeMap<u32, Entry>,
    sizes: BTreeMap<u32, u64>,
}

enum Status {
    Unrelated,
    Empty,
    Previous,
    Eligible(Container, RestoreParent),
}

impl Container {
    fn select(
        outer: &Outer,
        id: &str,
        owner: &Owner,
        current: &impl Fn() -> bool,
    ) -> io::Result<Status> {
        if outer.backups.proof.state() != State::Private || !current() {
            return Err(unsafe_object());
        }
        // Do not request WRITE_DAC on either directory, the Agent
        // database or any numbered sibling during discovery or preview.
        let Some(target) = Target::open(outer, id, false)? else {
            return Ok(Status::Unrelated);
        };
        match target.inspect(outer, owner)? {
            Selection::Empty => return Ok(Status::Empty),
            Selection::Present(copy) if copy.changes() => return Ok(Status::Previous),
            Selection::Present(_) => {}
        }
        let mut siblings = BTreeMap::new();
        let mut sizes = BTreeMap::new();
        let dir = &target.restore.pin.dir;
        for (i, n) in scope(&target, current)?.into_iter().enumerate() {
            if i % 16 == 0 && !current() {
                return Err(unsafe_object());
            }
            let label = n.to_string();
            // Use an exclusive read handle to prevent data writers,
            // renames and deletion. No file content is read.
            let file = dir.open_child(&label, READ, 0, OPEN, None)?;
            let info = named(&file, false, &label)?;
            if info.volume_serial_number != outer.volume {
                return Err(unsafe_object());
            }
            let proof = Evidence::read(&dir.identity, &file, false, Role::Private)?;
            sizes.insert(
                n,
                (u64::from(info.file_size_high) << 32) | u64::from(info.file_size_low),
            );
            siblings.insert(n, Entry { file, proof });
        }
        let pinned = Self {
            target,
            siblings,
            sizes,
        };
        let plan = pinned.inspect(outer, owner, current)?;
        Ok(Status::Eligible(pinned, plan))
    }

    fn inspect(
        &self,
        outer: &Outer,
        owner: &Owner,
        current: &impl Fn() -> bool,
    ) -> io::Result<RestoreParent> {
        let Selection::Present(copy) = self.target.inspect(outer, owner)? else {
            return Err(unsafe_object());
        };
        if !current()
            || !scope(&self.target, current)?
                .iter()
                .eq(self.siblings.keys())
        {
            return Err(unsafe_object());
        }
        for (index, (ordinal, guard)) in self.siblings.iter().enumerate() {
            if index % 16 == 0 && !current() {
                return Err(unsafe_object());
            }
            let info = named(&guard.file, false, &ordinal.to_string())?;
            if info.volume_serial_number != outer.volume {
                return Err(unsafe_object());
            }
            guard.proof.verify(
                &owner.profile.pin.dir.identity,
                &guard.file,
                false,
                Role::Private,
            )?;
        }
        prepare(
            copy,
            outer.backups.proof.state(),
            self.target.restore.proof.state(),
            &self.sizes,
        )
        .ok_or_else(unsafe_object)
    }

    fn plan(&self, outer: &Outer, guard: &Offline) -> io::Result<RestoreParent> {
        guard.check()?;
        if guard.markers[OPERATION].is_none()
            || !candidates(outer, &|| true)?.contains(&self.target.id)
        {
            return Err(unsafe_object());
        }
        let plan = self.inspect(outer, &guard.owner, &|| true)?;
        guard.check()?;
        Ok(plan)
    }

    // Stable before and after tightening. Include the restore directory's
    // own file ID and last data write here, its DACL and ChangeTime below.
    fn guards(&self, outer: &Outer, offline: &Offline) -> io::Result<Vec<u8>> {
        let mut bytes = offline.snapshot_header(DOMAIN);
        append_entry(&mut bytes, BACKUPS, Some(&outer.backups.proof));
        bytes.extend_from_slice(self.target.restore_name.as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(&self.target.restore.proof.object);
        append_entry(&mut bytes, PREVIOUS, Some(&self.target.archive.proof));
        for dir in [&offline.owner.profile, &outer.backups, &self.target.archive] {
            stamp(&mut bytes, &dir.pin.dir.handle)?;
        }
        for map in [&offline.markers, &offline.private] {
            for entry in map.values().flatten() {
                stamp(&mut bytes, &entry.file)?;
            }
        }
        for (name, item) in &self.target.members {
            append_entry(&mut bytes, name, item.as_ref().map(|item| &item.proof));
            if let Some(entry) = item {
                stamp(&mut bytes, &entry.file)?;
            }
        }
        bytes.extend_from_slice(&(self.siblings.len() as u64).to_le_bytes());
        for (n, item) in &self.siblings {
            append_entry(&mut bytes, &n.to_string(), Some(&item.proof));
            stamp(&mut bytes, &item.file)?;
        }
        Ok(bytes)
    }

    fn review(&self, outer: &Outer, offline: &Offline) -> io::Result<Vec<u8>> {
        let mut bytes = self.guards(outer, offline)?;
        append_entry(
            &mut bytes,
            &self.target.restore_name,
            Some(&self.target.restore.proof),
        );
        stamp(&mut bytes, &self.target.restore.pin.dir.handle)?;
        Ok(bytes)
    }

    fn apply(
        mut self,
        outer: &Outer,
        offline: &Offline,
        plan: &RestoreParent,
        reviewed: &[u8],
    ) -> io::Result<RestoreParent> {
        if !plan.change_directory
            || self.plan(outer, offline)? != *plan
            || self.review(outer, offline)? != reviewed
        {
            return Err(unsafe_object());
        }
        let elevated = folder(
            directory(&self.target)?,
            true,
            &self.target.restore_name,
            outer.volume,
        )?;
        if elevated.proof != self.target.restore.proof {
            return Err(unsafe_object());
        }
        self.target.restore = elevated;
        let id = &offline.owner.profile.pin.dir.identity;
        let sd = Descriptor::from_sddl(&id.sqlite_directory_sddl())?;
        let before = self.guards(outer, offline)?;
        if self.plan(outer, offline)? != *plan || self.review(outer, offline)? != reviewed {
            return Err(unsafe_object());
        }
        // Use the reviewed handle only. No recursive propagation helper.
        self.target.restore.protect(&sd)?;
        let result = self.plan(outer, offline)?;
        let mut expected = plan.clone();
        expected.change_directory = false;
        if result != expected
            || self.guards(outer, offline)? != before
            || !id.exact_sqlite_directory(self.target.restore.pin.dir.handle.as_handle())
        {
            return Err(unsafe_object());
        }
        Ok(result)
    }
}

fn inventory(
    profile: &Path,
    owner: &Owner,
    current: impl Fn() -> bool,
) -> io::Result<RestoreParents> {
    if !current() {
        return Err(unsafe_object());
    }
    let Some(outer) = Outer::open(profile, owner)? else {
        owner.check()?;
        if !current() || present(&profile.join(BACKUPS))? {
            return Err(unsafe_object());
        }
        return Ok(RestoreParents::default());
    };
    if outer.backups.proof.state() != State::Private {
        outer.check(owner)?;
        if !current() {
            return Err(unsafe_object());
        }
        return Ok(RestoreParents {
            backups_read_shared: true,
            ..Default::default()
        });
    }
    let names = candidates(&outer, &current)?;
    let mut report = RestoreParents {
        blocked: names.names.invalid,
        ..Default::default()
    };
    for id in &names.names.ids {
        if !current() {
            return Err(unsafe_object());
        }
        if !names.contains(id) {
            report.blocked += 1;
            continue;
        }
        match Container::select(&outer, id, owner, &current) {
            Ok(Status::Unrelated) => {}
            Ok(Status::Empty) => report.empty += 1,
            Ok(Status::Previous) => report.needs_previous += 1,
            Ok(Status::Eligible(_, item)) => report.parents.push(item),
            Err(_) => report.blocked += 1,
        }
    }
    if !current() || names != candidates(&outer, &current)? {
        return Err(unsafe_object());
    }
    outer.check(owner)?;
    Ok(report)
}

/// A display-only, revocable inventory. No contents or numeric identifiers
/// are exposed in the desktop report. A missing marker is never created.
pub fn inspect_restore_parents(
    profile: &Path,
    current: impl Fn() -> bool,
) -> io::Result<RestoreParents> {
    if !current() {
        return Err(unsafe_object());
    }
    let owner = Owner::open(profile)?;
    let root = &owner.profile.pin;
    let locks = inspect(root, Role::Marker, [OPERATION, JOURNAL])?;
    if locks[JOURNAL].is_some() || locks[OPERATION].is_none() {
        return Err(unsafe_object());
    }
    check_names(&locks)?;
    let live = || current() && check_entries(root, &locks, Role::Marker).is_ok();
    let report = inventory(profile, &owner, live)?;
    if !live() {
        return Err(unsafe_object());
    }
    Ok(report)
}

pub fn list_restore_parents_offline(profile: &Path) -> io::Result<RestoreParents> {
    let guard = Offline::open(profile)?;
    if guard.markers[OPERATION].is_none() {
        return Err(unsafe_object());
    }
    let report = inventory(profile, &guard.owner, || guard.check().is_ok())?;
    guard.check()?;
    Ok(report)
}

/// The caller must verify independent provenance and the entire prior
/// approval before consenting. Never display ACL or object evidence.
pub fn review_restore_parent_acl(
    profile: &Path,
    id: &str,
    request_change: bool,
    confirm: impl FnOnce(&RestoreParent, &BTreeMap<u32, u64>, &[u8]) -> bool,
) -> io::Result<Option<RestoreParent>> {
    if !valid_id(id) {
        return Err(unsafe_object());
    }
    let guard = Offline::open(profile)?;
    if guard.markers[OPERATION].is_none() {
        return Err(unsafe_object());
    }
    let outer = Outer::open(profile, &guard.owner)?.ok_or_else(unsafe_object)?;
    if !candidates(&outer, &|| true)?.contains(id) {
        return Err(unsafe_object());
    }
    let Status::Eligible(target, plan) = Container::select(&outer, id, &guard.owner, &|| true)?
    else {
        return Err(unsafe_object());
    };
    let reviewed = target.review(&outer, &guard)?;
    if target.plan(&outer, &guard)? != plan || target.review(&outer, &guard)? != reviewed {
        return Err(unsafe_object());
    }
    if !confirm(&plan, &target.sizes, &reviewed) || !request_change || !plan.change_directory {
        return Ok(None);
    }
    target.apply(&outer, &guard, &plan, &reviewed).map(Some)
}
