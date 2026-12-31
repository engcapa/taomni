//! Parse a bounded, kernel-supplied register of interface states. Neither
//! interface names nor class links are part of the public result.
use super::{Counts, Inventory, LIMIT};
use crate::kernel_registry::{Failure, Identity, Result};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
#[path = "registry_tests.rs"]
mod tests;

// Keep the pure fixture parser available for non-Linux unit tests and
// check our interpretation against the target ABI on every Linux build.
const ENABLED: u32 = 1;
const LOOP: u32 = 8;
const LOOP_HARDWARE: u16 = 772;
#[cfg(target_os = "linux")]
const _: () = {
    assert!(libc::IFF_UP as u32 == ENABLED);
    assert!(libc::IFF_LOOPBACK as u32 == LOOP);
    assert!(libc::ARPHRD_LOOPBACK == LOOP_HARDWARE);
};

pub(super) fn label(raw: &[u8]) -> Result<&str> {
    if raw.is_empty()
        || raw.len() > 15
        || !raw[0].is_ascii_alphanumeric()
        || !raw
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(c))
    {
        return Err(Failure::Changed);
    }
    std::str::from_utf8(raw).map_err(|_| Failure::Changed)
}

fn decimal(raw: &[u8], maximum: u32) -> Result<u32> {
    let digits = raw.strip_suffix(b"\n").ok_or(Failure::Changed)?;
    if digits.is_empty()
        || digits.len() > 10
        || !digits.iter().all(u8::is_ascii_digit)
        || (digits.len() > 1 && digits[0] == b'0')
    {
        return Err(Failure::Changed);
    }
    let n = std::str::from_utf8(digits)
        .ok()
        .and_then(|s| s.parse::<u32>().ok());
    n.filter(|&v| v <= maximum).ok_or(Failure::Changed)
}

fn flags(raw: &[u8]) -> Result<u32> {
    if raw == b"0\n" {
        return Ok(0);
    }
    let digits = raw
        .strip_prefix(b"0x")
        .and_then(|s| s.strip_suffix(b"\n"))
        .ok_or(Failure::Changed)?;
    if digits.is_empty()
        || digits.len() > 8
        || !digits.iter().all(|b| matches!(*b,b'0'..=b'9'|b'a'..=b'f'))
        || (digits[0] == b'0' && digits.len() > 1)
    {
        return Err(Failure::Changed);
    }
    u32::from_str_radix(
        std::str::from_utf8(digits).map_err(|_| Failure::Changed)?,
        16,
    )
    .map_err(|_| Failure::Changed)
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum State {
    Unknown,
    NotPresent,
    Down,
    LowerLayerDown,
    Testing,
    Dormant,
    Up,
}

impl State {
    fn parse(raw: &[u8]) -> Result<Self> {
        match raw {
            b"up\n" => Ok(Self::Up),
            b"down\n" => Ok(Self::Down),
            b"lowerlayerdown\n" => Ok(Self::LowerLayerDown),
            b"unknown\n" => Ok(Self::Unknown),
            b"dormant\n" => Ok(Self::Dormant),
            b"notpresent\n" => Ok(Self::NotPresent),
            b"testing\n" => Ok(Self::Testing),
            _ => Err(Failure::Changed),
        }
    }
    fn add(self, counts: &mut Counts) {
        match self {
            Self::Up => counts.up += 1,
            Self::Down => counts.down += 1,
            Self::LowerLayerDown => counts.lower_layer_down += 1,
            Self::Unknown => counts.unknown += 1,
            Self::Dormant => counts.dormant += 1,
            Self::NotPresent => counts.not_present += 1,
            Self::Testing => counts.testing += 1,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Entry {
    name: [u8; 32],
    route: [u8; 32],
    index: u32,
    kind: u16,
    bits: u32,
    state: State,
    marks: [Identity; 6],
}

impl Entry {
    pub(super) fn checked(
        name: &str,
        route: &[u8],
        values: [&[u8]; 4],
        marks: [Identity; 6],
    ) -> Result<Self> {
        label(name.as_bytes())?;
        crate::kernel_registry::physical(route, name, crate::kernel_registry::Family::Interface)?;
        let [index, kind, bits, state] = values;
        let index = decimal(index, i32::MAX as u32)?;
        let kind = decimal(kind, u32::from(u16::MAX))? as u16;
        let bits = flags(bits)?;
        let state = State::parse(state)?;
        if index == 0
            || (bits & LOOP != 0) != (kind == LOOP_HARDWARE)
            || (bits & ENABLED == 0 && state == State::Up)
        {
            return Err(Failure::Changed);
        }
        Ok(Self {
            name: Sha256::digest(name.as_bytes()).into(),
            route: Sha256::digest(route).into(),
            index,
            kind,
            bits,
            state,
            marks,
        })
    }

    fn capture(&self, digest: &mut Sha256, counts: &mut Counts) -> bool {
        digest.update(self.name);
        digest.update(self.route);
        digest.update(self.index.to_le_bytes());
        digest.update(self.kind.to_le_bytes());
        digest.update(self.bits.to_le_bytes());
        digest.update([self.state as u8]);
        for mark in self.marks {
            mark.append(digest)
        }
        if self.bits & LOOP != 0 {
            return true;
        }
        if self.bits & ENABLED == 0 {
            counts.disabled += 1;
        } else {
            counts.enabled += 1;
            self.state.add(counts);
        }
        false
    }
}

#[derive(PartialEq, Eq)]
pub(super) struct Snapshot {
    roots: [Identity; 2],
    entries: BTreeMap<u32, Entry>,
    inodes: BTreeSet<u64>,
}

impl Snapshot {
    pub(super) fn new(roots: [Identity; 2]) -> Result<Self> {
        if roots[0].fs != roots[1].fs
            || roots[0].inode == roots[1].inode
            || roots.iter().any(|m| m.inode == 0)
        {
            return Err(Failure::Changed);
        }
        Ok(Self {
            roots,
            entries: BTreeMap::new(),
            inodes: roots.into_iter().map(|m| m.inode).collect(),
        })
    }
    pub(super) fn insert(&mut self, item: Entry) -> Result<()> {
        if self.entries.len() >= LIMIT {
            return Err(Failure::Limit);
        }
        let mut seen = BTreeSet::new();
        if self.entries.contains_key(&item.index)
            || self
                .entries
                .values()
                .any(|old| old.name == item.name || old.route == item.route)
            || item.marks.iter().any(|m| {
                m.fs != self.roots[0].fs
                    || m.inode == 0
                    || self.inodes.contains(&m.inode)
                    || !seen.insert(m.inode)
            })
        {
            return Err(Failure::Changed);
        }
        self.inodes.extend(seen);
        self.entries.insert(item.index, item);
        Ok(())
    }

    pub(super) fn stable(&self, second: &Self, live: &dyn Fn() -> bool) -> Result<Inventory> {
        if self != second {
            return Err(Failure::Changed);
        }
        if self.entries.is_empty() {
            return Err(Failure::Unavailable);
        }
        if !live() {
            return Err(Failure::Revoked);
        }
        let mut hash = Sha256::new();
        hash.update(b"taomni.network.interface-summary.v1\0");
        for dir in self.roots {
            dir.append(&mut hash)
        }
        let mut counts = Counts::default();
        let mut loopbacks = 0;
        for entry in self.entries.values() {
            if entry.capture(&mut hash, &mut counts) {
                loopbacks += 1;
            }
        }
        if loopbacks != 1
            || !counts.valid()
            || self.entries.len() != 1 + usize::from(counts.enabled) + usize::from(counts.disabled)
        {
            return Err(Failure::Changed);
        }
        if !live() {
            return Err(Failure::Revoked);
        }
        Ok(Inventory {
            counts,
            fingerprint: hash.finalize().into(),
        })
    }
}
