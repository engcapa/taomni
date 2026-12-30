//! The pending package must still be complete. Only one fixed primary
//! member can receive WRITE_DAC after the owner's second decision.
use super::*;
use crate::committed_journal::{REMAINDER_LIMIT, Staged};

#[path = "windows_pending_disposal.rs"]
mod disposal;

pub(super) struct Package {
    pending: Region,
    databases: Region,
    pub(super) subject: Option<Entry>,
    names: Vec<&'static str>,
    target_name: &'static str,
    shared_peers: bool,
}

impl Package {
    pub(super) fn open(
        path: &Path,
        volume: u32,
        names: Vec<&'static str>,
        private: bool,
    ) -> io::Result<Self> {
        Self::pin_selection(path, volume, names, private, None)
    }

    pub(super) fn for_companion(
        path: &Path,
        volume: u32,
        names: Vec<&'static str>,
        choice: Companion,
    ) -> io::Result<Self> {
        Self::pin_selection(path, volume, names, false, Some(choice))
    }

    fn pin_selection(
        path: &Path,
        volume: u32,
        names: Vec<&'static str>,
        private: bool,
        choice: Option<Companion>,
    ) -> io::Result<Self> {
        let target_name = match choice {
            None => MEMBERS[0],
            Some(member) if !private => member.target(&names).ok_or_else(unsafe_object)?,
            Some(_) => return Err(unsafe_object()),
        };
        if !names.contains(&MEMBERS[0]) || !(1..=3).contains(&names.len()) {
            return Err(unsafe_object());
        }
        let pending = Region::open(path.join(STAGED), [], volume)?;
        let databases = Region::open(
            pending.path.join(DATABASES),
            names.iter().copied().filter(|v| *v != target_name),
            volume,
        )?;
        let subject = Self::pin(&databases.folder, target_name, volume, private, false)?;
        Ok(Self {
            pending,
            databases,
            subject: Some(subject),
            target_name,
            names,
            shared_peers: false,
        })
    }

    fn pin(
        parent: &Folder,
        name: &'static str,
        volume: u32,
        private: bool,
        write: bool,
    ) -> io::Result<Entry> {
        if ![MEMBERS[0], SESSION[0], NOTES[0]].contains(&name) || private && write {
            return Err(unsafe_object());
        }
        let root = &parent.pin.dir;
        let file = root.open_child(
            name,
            READ | if write { WRITE_DAC } else { 0 },
            0,
            OPEN,
            None,
        )?;
        if named(&file, false, name)?.volume_serial_number != volume || size(&file)? == 0 {
            return Err(unsafe_object());
        }
        let role = if private { Role::Private } else { Role::Target };
        let proof = Evidence::read(&root.identity, &file, false, role)?;
        Ok(Entry { file, proof })
    }

    pub(super) fn target(&self) -> io::Result<&Entry> {
        self.subject.as_ref().ok_or_else(unsafe_object)
    }

    pub(super) fn upgrade(&mut self, volume: u32) -> io::Result<()> {
        let old = self.subject.take().ok_or_else(unsafe_object)?;
        if !old.proof.change {
            return Err(unsafe_object());
        }
        drop(old.file);
        let elevated = Self::pin(
            &self.databases.folder,
            self.target_name,
            volume,
            false,
            true,
        )?;
        if old.proof != elevated.proof {
            return Err(unsafe_object());
        }
        self.subject = Some(elevated);
        Ok(())
    }

    pub(super) fn snapshot(
        &self,
        owner: &Owner,
        volume: u32,
        skip_acl: bool,
        out: &mut Vec<u8>,
    ) -> io::Result<()> {
        owner.check()?;
        note(&self.pending.folder, owner, STAGED, volume, out)?;
        note(&self.databases.folder, owner, DATABASES, volume, out)?;
        exact(&self.pending.path, [DATABASES.to_owned()])?;
        exact(
            &self.databases.path,
            self.names.iter().map(|v| (*v).to_owned()),
        )?;
        if self.shared_peers {
            self.group_peers(volume, out)?;
        } else {
            guards::records(
                &self.databases.folder.pin,
                &self.databases.entries,
                volume,
                out,
            )?;
        }
        let entry = self.target()?;
        entry.proof.verify(
            &owner.profile.pin.dir.identity,
            &entry.file,
            false,
            Role::Target,
        )?;
        if named(&entry.file, false, self.target_name)?.volume_serial_number != volume {
            return Err(unsafe_object());
        }
        if skip_acl {
            out.extend_from_slice(&entry.proof.object);
        } else {
            append_entry(out, self.target_name, Some(&entry.proof));
            stamp(out, &entry.file)?;
        }
        Ok(())
    }

    // During the authorized direct restore the expected lengths and
    // digests come only from the reviewed manifest. An offline call must
    // instead hash all actual bytes against the independently kept record.
    pub(super) fn identity(
        &self,
        owner: &Owner,
        volume: u32,
        source: Option<&Staged>,
        left: &mut u64,
    ) -> io::Result<[u8; 32]> {
        let mut before = Vec::new();
        self.snapshot(owner, volume, false, &mut before)?;
        let mut sink = Sha256::new();
        sink.update(b"taomni.agent.pending.original.files.v1\0");
        sink.update(site(owner)?);
        for dir in [&self.pending, &self.databases] {
            sink.update(&dir.folder.proof.object);
        }
        let mut cap = REMAINDER_LIMIT;
        // The original v1 producer and all consumers hash the same ordered
        // names, objects and bytes. Selection cannot change the witness.
        for &name in &self.names {
            let entry = if name == self.target_name {
                self.target()?
            } else {
                self.databases
                    .entries
                    .get(name)
                    .and_then(Option::as_ref)
                    .ok_or_else(unsafe_object)?
            };
            let bytes = size(&entry.file)?;
            cap = cap.checked_sub(bytes).ok_or_else(unsafe_object)?;
            if bytes == 0 || (source.is_some() && entry.proof.change) {
                return Err(unsafe_object());
            }
            let sha = match source {
                None => guards::hash_file(&entry.file, left, true)?,
                Some(original) => {
                    let (digest, n) = original.get(name).ok_or_else(unsafe_object)?;
                    if *n != bytes {
                        return Err(unsafe_object());
                    }
                    digest.clone()
                }
            };
            sink.update(name.as_bytes());
            sink.update([0u8]);
            sink.update(bytes.to_le_bytes());
            sink.update(sha.as_bytes());
            sink.update(&entry.proof.object);
        }
        let mut after = Vec::new();
        self.snapshot(owner, volume, false, &mut after)?;
        if before != after {
            return Err(unsafe_object());
        }
        Ok(sink.finalize().into())
    }
}

use crate::committed_journal::staged_group::Layout;

impl Package {
    // A group inspection pins every file without WRITE_DAC. Role::Target
    // here validates legacy read sharing only. The selected subject alone
    // can subsequently be reopened by upgrade for a descriptor change.
    pub(super) fn group(path: &Path, volume: u32, layout: Layout) -> io::Result<Self> {
        let pending = Region::open(path.join(STAGED), [], volume)?;
        let mut databases = Region::open(pending.path.join(DATABASES), [], volume)?;
        let target_name = layout.target.name();
        let mut names = Vec::new();
        for role in layout.primaries {
            let name = role.name();
            names.push(name);
            if name != target_name {
                let entry = Self::pin(&databases.folder, name, volume, false, false)?;
                if databases.entries.insert(name, Some(entry)).is_some() {
                    return Err(unsafe_object());
                }
            }
        }
        let subject = Self::pin(&databases.folder, target_name, volume, false, false)?;
        Ok(Self {
            pending,
            databases,
            subject: Some(subject),
            target_name,
            names,
            shared_peers: true,
        })
    }

    fn group_peers(&self, volume: u32, out: &mut Vec<u8>) -> io::Result<()> {
        if self.databases.entries.len() + 1 != self.names.len() {
            return Err(unsafe_object());
        }
        out.extend_from_slice(b"taomni.pending.shared-read.peers.v1\0");
        for (name, row) in &self.databases.entries {
            let entry = row.as_ref().ok_or_else(unsafe_object)?;
            if *name == self.target_name
                || !self.names.contains(name)
                || named(&entry.file, false, name)?.volume_serial_number != volume
            {
                return Err(unsafe_object());
            }
            entry.proof.verify(
                &self.databases.folder.pin.dir.identity,
                &entry.file,
                false,
                Role::Target,
            )?;
            append_entry(out, name, Some(&entry.proof));
            stamp(out, &entry.file)?;
        }
        Ok(())
    }

    pub(super) fn group_rows(&self, layout: Layout) -> io::Result<Vec<Member>> {
        if !self.shared_peers
            || layout.target.name() != self.target_name
            || self
                .names
                .iter()
                .copied()
                .ne(layout.primaries.iter().map(|p| p.name()))
        {
            return Err(unsafe_object());
        }
        layout
            .primaries
            .iter()
            .map(|&primary| {
                let entry = if primary == layout.target {
                    self.target()?
                } else {
                    self.databases
                        .entries
                        .get(primary.name())
                        .and_then(Option::as_ref)
                        .ok_or_else(unsafe_object)?
                };
                Ok(Member {
                    primary,
                    bytes: size(&entry.file)?,
                    shared_read: entry.proof.change,
                })
            })
            .collect()
    }
}
