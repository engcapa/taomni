//! Interpret only canonical kernel names and fixed registry metadata.
//! Never attach physical USB paths, serial identifiers or device numbers
//! to a result. These proofs stay inside the native read boundary.
use super::{Failure, Inventory, LIMIT};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[cfg(test)]
#[path = "registry_tests.rs"]
mod tests;

pub(super) type Result<T> = std::result::Result<T, Failure>;

#[derive(Clone, Copy, PartialOrd, Ord, PartialEq, Eq)]
pub(super) enum Port {
    Acm(u32),
    Usb(u32),
}

fn number(bytes: &[u8], maximum: u32) -> Result<u32> {
    if bytes.is_empty()
        || bytes.len() > 7
        || !bytes.iter().all(u8::is_ascii_digit)
        || (bytes.len() > 1 && bytes[0] == b'0')
    {
        return Err(Failure::Changed);
    }
    let n = bytes
        .iter()
        .fold(0u32, |n, c| n * 10 + u32::from(*c - b'0'));
    if n > maximum {
        Err(Failure::Changed)
    } else {
        Ok(n)
    }
}

impl Port {
    pub(super) fn parse(bytes: &[u8]) -> Result<Option<Self>> {
        if let Some(id) = bytes.strip_prefix(b"ttyACM") {
            return Ok(Some(Self::Acm(number(id, 4095)?)));
        }
        if let Some(id) = bytes.strip_prefix(b"ttyUSB") {
            return Ok(Some(Self::Usb(number(id, 4095)?)));
        }
        Ok(None)
    }

    pub(super) fn name(self) -> String {
        match self {
            Self::Acm(i) => format!("ttyACM{i}"),
            Self::Usb(i) => format!("ttyUSB{i}"),
        }
    }
}

// Both links must name exactly the same ordinary path below /sys/devices.
// The two parent segments describe the fixed depth of class/tty and dev/char.
// Kernel link bytes are validated before using the relative component list.
pub(super) fn physical<'a>(target: &'a [u8], port: &str) -> Result<&'a str> {
    if target.len() > 1024 {
        return Err(Failure::Limit);
    }
    let path = std::str::from_utf8(target)
        .map_err(|_| Failure::Changed)?
        .strip_prefix("../../")
        .ok_or(Failure::Changed)?;
    let components = path.split('/').collect::<Vec<_>>();
    if !(5..=32).contains(&components.len())
        || components[0] != "devices"
        || components[1] == "virtual"
        || components[components.len() - 2] != "tty"
        || components.last().copied() != Some(port)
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

pub(super) fn device_number(value: &[u8]) -> Result<(u32, u32)> {
    let raw = value.strip_suffix(b"\n").ok_or(Failure::Changed)?;
    let separator = raw
        .iter()
        .position(|c| *c == b':')
        .ok_or(Failure::Changed)?;
    let major = number(&raw[..separator], 4095)?;
    if major == 0 {
        return Err(Failure::Changed);
    }
    Ok((major, number(&raw[separator + 1..], 1048575)?))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Identity {
    pub fs: u64,
    pub inode: u64,
    pub changed: i64,
    pub nanos: i64,
}

impl Identity {
    fn append(self, digest: &mut Sha256) {
        digest.update(self.fs.to_le_bytes());
        digest.update(self.inode.to_le_bytes());
        digest.update(self.changed.to_le_bytes());
        digest.update(self.nanos.to_le_bytes());
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Witness {
    pub node: (u32, u32),
    pub route: [u8; 32],
    pub class_link: Identity,
    pub target: Identity,
    pub dev_file: Identity,
    pub device_link: Identity,
}

#[derive(PartialEq, Eq)]
pub(super) struct Snapshot {
    roots: [Identity; 3],
    rows: BTreeMap<Port, Witness>,
}

impl Snapshot {
    pub(super) fn new(roots: [Identity; 3]) -> Self {
        Self {
            roots,
            rows: BTreeMap::new(),
        }
    }

    pub(super) fn insert(&mut self, port: Port, item: Witness) -> Result<()> {
        if self.rows.len() >= LIMIT {
            return Err(Failure::Limit);
        }
        if self.rows.contains_key(&port)
            || self.rows.values().any(|old| {
                old.node == item.node
                    || old.target == item.target
                    || old.class_link == item.class_link
                    || old.device_link == item.device_link
                    || old.dev_file == item.dev_file
            })
        {
            return Err(Failure::Changed);
        }
        self.rows.insert(port, item);
        Ok(())
    }

    pub(super) fn stable(self, second: &Self, live: &dyn Fn() -> bool) -> Result<Inventory> {
        if &self != second {
            return Err(Failure::Changed);
        }
        if !live() {
            return Err(Failure::Revoked);
        }
        let mut hash = Sha256::new();
        hash.update(b"taomni.serial.kernel-registration.v1\0");
        for directory in self.roots {
            directory.append(&mut hash);
        }
        let mut names = Vec::with_capacity(self.rows.len());
        for (port, w) in self.rows {
            let name = port.name();
            hash.update(name.as_bytes());
            hash.update([0u8]);
            hash.update(w.node.0.to_le_bytes());
            hash.update(w.node.1.to_le_bytes());
            hash.update(w.route);
            for entry in [w.class_link, w.target, w.dev_file, w.device_link] {
                entry.append(&mut hash);
            }
            names.push(name);
        }
        if !live() {
            return Err(Failure::Revoked);
        }
        Ok(Inventory {
            names,
            fingerprint: hash.finalize().into(),
        })
    }
}
