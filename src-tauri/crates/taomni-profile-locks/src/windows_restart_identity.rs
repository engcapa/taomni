//! Bind a handle already opened by the restore owner to its exact private
//! parent and local name. Never expose payload bytes, DACLs or SID data.
use super::*;

/// An in-memory comparison key for the duration of one recovery attempt.
/// This cannot authorize a new operation or attest a historical DACL.
pub fn restart_identity(path: &Path, file: &File) -> io::Result<[u8; 32]> {
    let (parent, name) = parts(path)?;
    let folder = Folder::pin(parent, Role::Private, false)?;
    let dir = &folder.pin.dir;
    let owner = &dir.identity;
    let source = named(file, false, name)?;
    let parent_info = identified(&dir.handle, true)?;
    if source.volume_serial_number != parent_info.volume_serial_number {
        return Err(unsafe_object());
    }
    let proof = Evidence::read(owner, file, false, Role::Private)?;
    // Never read from the second handle. A relative reopen through the
    // original parent prevents aliases or a path switch from matching.
    let current = dir.open_child(name, READ, SHARE_READ, OPEN, None)?;
    proof.verify(owner, &current, false, Role::Private)?;
    let mut bytes = zeroize::Zeroizing::new(Vec::new());
    bytes.extend_from_slice(b"taomni.restore.restart-source.v1\0");
    // Files placed directly in the profile can outlive a journal rewrite.
    // Never bind their parent timestamps, only its actual identity and ACL.
    bytes.extend_from_slice(&parent_info.volume_serial_number.to_le_bytes());
    bytes.extend_from_slice(&parent_info.index_low.to_le_bytes());
    bytes.extend_from_slice(&parent_info.index_high.to_le_bytes());
    bytes.extend_from_slice(&owner.safety_evidence(dir.handle.as_handle())?);
    proof.append(&mut bytes);
    stamp(&mut bytes, file)?;
    folder.verify(owner)?;
    if owner != &LogonIdentity::current()? {
        return Err(unsafe_object());
    }
    Ok(Sha256::digest(bytes.as_slice()).into())
}
