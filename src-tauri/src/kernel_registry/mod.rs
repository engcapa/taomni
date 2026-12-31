//! Private bounded Linux registry primitives used by two read-only summaries.
//! Names and paths never leave their respective native readers.
#[cfg(any(test, target_os = "linux"))]
use sha2::{Digest, Sha256};
#[cfg(target_os = "linux")]
pub(crate) mod linux;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    Unavailable,
    Changed,
    Limit,
    Revoked,
}

#[cfg(any(test, target_os = "linux"))]
pub(crate) type Result<T> = std::result::Result<T, Failure>;

#[cfg(any(test, target_os = "linux"))]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Family {
    Serial,
    Interface,
}

#[cfg(any(test, target_os = "linux"))]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Identity {
    pub fs: u64,
    pub inode: u64,
    pub changed: i64,
    pub nanos: i64,
}

#[cfg(any(test, target_os = "linux"))]
impl Identity {
    pub(crate) fn append(self, digest: &mut Sha256) {
        digest.update(self.fs.to_le_bytes());
        digest.update(self.inode.to_le_bytes());
        digest.update(self.changed.to_le_bytes());
        digest.update(self.nanos.to_le_bytes());
    }
}

// Validate the complete kernel link before opening its target below /sys/devices.
// The two parent segments describe the fixed depth of class/tty, dev/char or class/net.
// Kernel link bytes are validated before using the relative component list.
#[cfg(any(test, target_os = "linux"))]
pub(crate) fn physical<'a>(target: &'a [u8], label: &str, family: Family) -> Result<&'a str> {
    if target.len() > 1024 {
        return Err(Failure::Limit);
    }
    let path = std::str::from_utf8(target)
        .map_err(|_| Failure::Changed)?
        .strip_prefix("../../")
        .ok_or(Failure::Changed)?;
    let components = path.split('/').collect::<Vec<_>>();
    let (minimum, kind) = match family {
        Family::Serial => (5, "tty"),
        Family::Interface => (4, "net"),
    };
    if !(minimum..=32).contains(&components.len())
        || components[0] != "devices"
        || (family == Family::Serial && components[1] == "virtual")
        || components[components.len() - 2] != kind
        || components.last().copied() != Some(label)
        || components.iter().any(|part| {
            part.is_empty()
                || part.len() > 128
                || matches!(*part, "." | "..")
                || !part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._:-@".contains(&b))
        })
    {
        return Err(Failure::Changed);
    }
    Ok(path)
}
