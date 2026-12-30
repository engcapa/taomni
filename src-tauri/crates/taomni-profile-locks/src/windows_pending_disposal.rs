//! Only the narrow, already authorized direct cleanup can enter here.
//! This consumes the original private handles. No path from a caller,
//! recursive removal, repair or reopened journal is accepted.
use super::*;
use crate::windows_private_files::{DELETE, set_disposition};
use std::os::windows::fs::OpenOptionsExt;

fn change_time(file: &File) -> io::Result<Vec<u8>> {
    let mut result = Vec::new();
    stamp(&mut result, file)?;
    Ok(result)
}

// Removing a known child changes its parent directory's last-write
// timestamp. The same handle remains pinned. Keep its original owner,
// exact ACL, volume, file ID and creation time. No other object is adopted.
fn refresh(dir: &mut Folder, owner: &Owner) -> io::Result<()> {
    let id = &owner.profile.pin.dir.identity;
    let after = Evidence::read(id, &dir.pin.dir.handle, true, Role::Private)?;
    const STABLE_BYTES: usize = 5 * std::mem::size_of::<u32>();
    if dir.proof.change
        || after.change
        || after.acl != dir.proof.acl
        || dir.proof.object.len() < STABLE_BYTES
        || dir.proof.object.get(..STABLE_BYTES) != after.object.get(..STABLE_BYTES)
    {
        return Err(unsafe_object());
    }
    dir.proof = after;
    dir.verify(id)
}

fn empty(region: Region, owner: &Owner, name: &'static str, volume: u32) -> io::Result<()> {
    if !region.entries.is_empty() || !matches!(name, DATABASES | STAGED) {
        return Err(unsafe_object());
    }
    let id = &owner.profile.pin.dir.identity;
    region.folder.verify(id)?;
    exact(&region.path, [])?;
    let timestamp = change_time(&region.folder.pin.dir.handle)?;
    let before = region.folder.proof;
    // Only release this leaf. Its verified parent and every higher
    // directory remain pinned without FILE_SHARE_DELETE throughout.
    drop(region.folder.pin);
    let handle = OpenOptions::new()
        .access_mode(READ | 0x20 | DELETE)
        .share_mode(SHARE_READ | SHARE_WRITE)
        .custom_flags(DIRECTORY_HANDLE_FLAGS)
        .open(&region.path)?;
    if named(&handle, true, name)?.volume_serial_number != volume
        || change_time(&handle)? != timestamp
    {
        return Err(unsafe_object());
    }
    before.verify(id, &handle, true, Role::Private)?;
    owner.check()?;
    // The kernel refuses nonempty directories. Never recursively visit
    // a file which appeared between the enumeration and this operation.
    set_disposition(&handle)?;
    drop(handle);
    if present(&region.path)? {
        return Err(unsafe_object());
    }
    Ok(())
}

impl Package {
    pub(in super::super) fn verify_original(
        &self,
        owner: &Owner,
        volume: u32,
        expected: &[&str],
        source: &Staged,
        left: &mut u64,
    ) -> io::Result<[u8; 32]> {
        if self.names.as_slice() != expected
            || self.target_name != MEMBERS[0]
            || self.target()?.proof.change
        {
            return Err(unsafe_object());
        }
        let actual = self.identity(owner, volume, None, left)?;
        if actual != self.identity(owner, volume, Some(source), left)? {
            return Err(unsafe_object());
        }
        Ok(actual)
    }

    fn retire(
        &mut self,
        owner: &Owner,
        volume: u32,
        name: &'static str,
        source: &Staged,
        left: &mut u64,
    ) -> io::Result<()> {
        let expected = self.names.clone();
        if expected.is_empty()
            || !expected.contains(&name)
            || self.target_name != MEMBERS[0]
            || (name == MEMBERS[0]) != (expected.len() == 1)
        {
            return Err(unsafe_object());
        }
        self.verify_original(owner, volume, &expected, source, left)?;
        let slot = if name == MEMBERS[0] {
            &mut self.subject
        } else {
            self.databases
                .entries
                .get_mut(name)
                .ok_or_else(unsafe_object)?
        };
        let original = slot.take().ok_or_else(unsafe_object)?;
        let before = change_time(&original.file)?;
        drop(original.file);
        let dir = &self.databases.folder.pin.dir;
        let file = dir.open_child(name, READ | DELETE, 0, OPEN, None)?;
        if original.proof.change
            || named(&file, false, name)?.volume_serial_number != volume
            || change_time(&file)? != before
        {
            return Err(unsafe_object());
        }
        original
            .proof
            .verify(&dir.identity, &file, false, Role::Private)?;
        *slot = Some(Entry {
            file,
            proof: original.proof,
        });
        self.verify_original(owner, volume, &expected, source, left)?;
        let selected = if name == MEMBERS[0] {
            self.subject.take()
        } else {
            self.databases.entries.remove(name).flatten()
        }
        .ok_or_else(unsafe_object)?;
        if change_time(&selected.file)? != before {
            return Err(unsafe_object());
        }
        selected
            .proof
            .verify(&dir.identity, &selected.file, false, Role::Private)?;
        owner.check()?;
        set_disposition(&selected.file)?;
        drop(selected);
        self.names.retain(|v| *v != name);
        refresh(&mut self.databases.folder, owner)?;
        exact(
            &self.databases.path,
            self.names.iter().map(|v| (*v).to_owned()),
        )?;
        exact(&self.pending.path, [DATABASES.to_owned()])
    }

    pub(in super::super) fn remove_next(
        &mut self,
        owner: &Owner,
        volume: u32,
        phase: StagePrefix,
        source: &Staged,
        left: &mut u64,
    ) -> io::Result<[u8; 32]> {
        let name = *phase.removed.last().ok_or_else(unsafe_object)?;
        if ![NOTES[0], SESSION[0]].contains(&name)
            || self.names.len() != phase.remaining.len() + 1
            || !self
                .names
                .iter()
                .copied()
                .filter(|v| *v != name)
                .eq(phase.remaining.iter().copied())
        {
            return Err(unsafe_object());
        }
        self.retire(owner, volume, name, source, left)?;
        self.verify_original(owner, volume, phase.remaining, source, left)
    }

    pub(in super::super) fn finish_original(
        mut self,
        owner: &Owner,
        volume: u32,
        source: &Staged,
        left: &mut u64,
    ) -> io::Result<()> {
        if self.names != [MEMBERS[0]] {
            return Err(unsafe_object());
        }
        self.retire(owner, volume, MEMBERS[0], source, left)?;
        empty(self.databases, owner, DATABASES, volume)?;
        refresh(&mut self.pending.folder, owner)?;
        empty(self.pending, owner, STAGED, volume)
    }
}
