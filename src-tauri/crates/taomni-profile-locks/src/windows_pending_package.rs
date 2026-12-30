//! The pending package must still be complete. Only one fixed Agent
//! member can receive WRITE_DAC after the owner's second decision.
use super::*;
use crate::committed_journal::{REMAINDER_LIMIT, Staged};

pub(super) struct Package {
    pending: Region,
    databases: Region,
    pub(super) subject: Option<Entry>,
    names: Vec<&'static str>,
}

impl Package {
    pub(super) fn open(
        path: &Path,
        volume: u32,
        names: Vec<&'static str>,
        private: bool,
    ) -> io::Result<Self> {
        if !names.contains(&MEMBERS[0]) || !(1..=3).contains(&names.len()) {
            return Err(unsafe_object());
        }
        let pending = Region::open(path.join(STAGED), [], volume)?;
        let databases = Region::open(
            pending.path.join(DATABASES),
            names.iter().copied().filter(|v| *v != MEMBERS[0]),
            volume,
        )?;
        let subject = Self::pin(&databases.folder, volume, private, false)?;
        Ok(Self {
            pending,
            databases,
            subject: Some(subject),
            names,
        })
    }

    fn pin(parent: &Folder, volume: u32, private: bool, write: bool) -> io::Result<Entry> {
        let root = &parent.pin.dir;
        let file = root.open_child(
            MEMBERS[0],
            READ | if write { WRITE_DAC } else { 0 },
            0,
            OPEN,
            None,
        )?;
        if named(&file, false, MEMBERS[0])?.volume_serial_number != volume || size(&file)? == 0 {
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
        let elevated = Self::pin(&self.databases.folder, volume, false, true)?;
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
        guards::records(
            &self.databases.folder.pin,
            &self.databases.entries,
            volume,
            out,
        )?;
        let entry = self.target()?;
        entry.proof.verify(
            &owner.profile.pin.dir.identity,
            &entry.file,
            false,
            Role::Target,
        )?;
        if named(&entry.file, false, MEMBERS[0])?.volume_serial_number != volume {
            return Err(unsafe_object());
        }
        if skip_acl {
            out.extend_from_slice(&entry.proof.object);
        } else {
            append_entry(out, MEMBERS[0], Some(&entry.proof));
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
        for &name in &self.names {
            let entry = if name == MEMBERS[0] {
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
