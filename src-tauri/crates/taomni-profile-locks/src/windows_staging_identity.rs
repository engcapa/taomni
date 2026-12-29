//! Ancestors need not be owned by the user, but no other regular
//! account may remove, redirect, rewrite or take over a child.
use super::{LogonIdentity, actual_acl};
use std::{io, os::windows::io::BorrowedHandle};

impl LogonIdentity {
    pub(crate) fn staging_ancestor(&self, file: BorrowedHandle<'_>) -> io::Result<Vec<u8>> {
        let acl = actual_acl(file)?;
        if !self.trusted_ancestor_acl(&acl) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut snapshot = acl.owner.into_bytes();
        snapshot.push(0);
        snapshot.push(u8::from(acl.protected));
        for entry in acl.entries {
            snapshot.extend([entry.kind, entry.flags]);
            snapshot.extend_from_slice(&entry.mask.to_le_bytes());
            snapshot.extend_from_slice(entry.sid.as_bytes());
            snapshot.push(0);
        }
        Ok(snapshot)
    }
}
