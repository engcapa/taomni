//! Preview the fixed profile with read handles. Only an accepted, still
//! current review can acquire narrowly scoped ACL handles, one per change.
use super::*;
use crate::{profile_inventory::Plan, safety_copy::State};
use directory_review::DirectoryReview;

// SYNCHRONIZE (synchronous NtCreateFile), READ_CONTROL, FILE_READ_ATTRIBUTES.
// No data read/write, delete, ownership transfer or child creation rights.
pub(super) const ACL_ACCESS: u32 = WRITE_DAC | 0x0012_0080;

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

pub(super) fn stamp(bytes: &mut Vec<u8>, file: &File) -> io::Result<()> {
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

#[derive(PartialEq)]
pub(super) struct Proof {
    object: Vec<u8>,
    policy: Vec<u8>,
}

impl Proof {
    pub(super) fn read(root: &Root, file: &File, directory: bool) -> io::Result<Self> {
        let mut object = Vec::new();
        append_identity(&mut object, file_info(file, directory)?);
        let mut policy = root.dir.identity.safety_evidence(file.as_handle())?;
        stamp(&mut policy, file)?;
        Ok(Self { object, policy })
    }

    pub(super) fn append(&self, snapshot: &mut Vec<u8>) {
        for field in [&self.object, &self.policy] {
            snapshot.extend_from_slice(&(field.len() as u64).to_le_bytes());
            snapshot.extend_from_slice(field);
        }
    }

    pub(super) fn same_object(&self, other: &Self) -> bool {
        self.object == other.object
    }
}

struct Member {
    pin: File,
    proof: Proof,
    state: State,
}

fn inspect(root: &Root, file: &File) -> io::Result<(Proof, State)> {
    let proof = Proof::read(root, file, false)?;
    let identity = &root.dir.identity;
    let state = if identity.verify_sqlite_acl(file.as_handle(), false) {
        State::Private
    } else {
        identity.legacy_read_acl(file.as_handle())?;
        State::SharedRead
    };
    Ok((proof, state))
}

impl Member {
    fn pin(root: &Root, name: &str) -> io::Result<Option<Self>> {
        let pin = match root.dir.open_child(name, READ, 0, OPEN, None) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let (proof, state) = inspect(root, &pin)?;
        Ok(Some(Self { pin, proof, state }))
    }

    fn verify(&self, root: &Root, file: &File) -> io::Result<()> {
        let (proof, state) = inspect(root, file)?;
        if self.proof != proof || self.state != state {
            return Err(unsafe_object());
        }
        Ok(())
    }

    fn apply(&mut self, root: &Root, writer: &File, sd: &Descriptor) -> io::Result<()> {
        if self.state != State::SharedRead {
            return Err(unsafe_object());
        }
        self.verify(root, writer)?;
        apply_dacl(writer, sd)?;
        let (fresh, state) = inspect(root, &self.pin)?;
        if state != State::Private
            || !self.proof.same_object(&fresh)
            || !root
                .dir
                .identity
                .verify_private_file_dacl(self.pin.as_handle())
        {
            return Err(unsafe_object());
        }
        self.proof = fresh;
        self.state = state;
        self.verify(root, writer)
    }
}

struct Profile {
    directory: DirectoryReview,
    members: [Option<Member>; PROFILE_FILES.len()],
}

impl Profile {
    fn pin(path: &Path, root: &Root, include_root: bool) -> io::Result<(Self, Plan)> {
        let directory = DirectoryReview::pin(path, root, include_root)?;
        let mut members = std::array::from_fn(|_| None);
        for (index, name) in PROFILE_FILES.iter().enumerate() {
            members[index] = Member::pin(root, name)?;
        }
        let states = members
            .each_ref()
            .map(|item| item.as_ref().map_or(State::Missing, |member| member.state));
        let plan = Plan::new(include_root.then_some(directory.change), states)
            .ok_or_else(unsafe_object)?;
        Ok((Self { directory, members }, plan))
    }

    fn verify(&self, root: &Root) -> io::Result<()> {
        self.directory.recheck(root)?;
        for (name, member) in PROFILE_FILES.into_iter().zip(&self.members) {
            if let Some(member) = member {
                member.verify(root, &member.pin)?;
            } else if Member::pin(root, name)?.is_some() {
                return Err(unsafe_object());
            }
        }
        Ok(())
    }

    fn snapshot(&self, plan: &Plan) -> Vec<u8> {
        let mut bytes = plan.snapshot();
        self.directory.append(&mut bytes);
        for member in self.members.iter().flatten() {
            member.proof.append(&mut bytes);
        }
        bytes
    }

    fn apply(&mut self, path: &Path, root: &mut Root, plan: &Plan) -> io::Result<()> {
        self.verify(root)?;
        // Acquire all required rights before the first mutation. Read pins
        // stay live without sharing delete, even for members already private.
        let directory = self.directory.acquire(path, root)?;
        let mut writers = Vec::new();
        for (i, name) in plan.file_changes() {
            let writer = root
                .dir
                .open_child(name, ACL_ACCESS, SHARE_READ, OPEN, None)?;
            self.members[i]
                .as_ref()
                .ok_or_else(unsafe_object)?
                .verify(root, &writer)?;
            writers.push((i, writer));
        }
        // A partial failure never widens permissions or protects a shared
        // root prematurely. The caller must obtain new approval to resume.
        let sd = Descriptor::from_sddl(&root.dir.identity.private_file_sddl())?;
        for (i, writer) in &writers {
            self.verify(root)?;
            self.members[*i]
                .as_mut()
                .ok_or_else(unsafe_object)?
                .apply(root, writer, &sd)?;
        }
        self.verify(root)?;
        self.directory.apply(root, directory.as_ref())?;
        self.verify(root)?;
        root.verify()?;
        for member in self.members.iter().flatten() {
            root.verify_file(&member.pin)?;
        }
        Ok(())
    }
}

pub(super) fn review(
    path: &Path,
    include_root: bool,
    confirm: impl FnOnce(&[&'static str], &[u8]) -> bool,
) -> io::Result<bool> {
    let mut root = Root::pin(path, false)?;
    let (mut profile, plan) = Profile::pin(path, &root, include_root)?;
    profile.verify(&root)?;
    let names = plan.changes();
    if !confirm(&names, &profile.snapshot(&plan)) || names.is_empty() {
        return Ok(false);
    }
    profile.apply(path, &mut root, &plan)?;
    Ok(true)
}

#[cfg(test)]
#[path = "windows_profile_approval_tests.rs"]
mod tests;
