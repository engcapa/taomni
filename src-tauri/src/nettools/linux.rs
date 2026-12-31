//! Offline Linux-only kernel metadata. Never use a socket, netlink,
//! getifaddrs, DNS, a proxy, a child process or an active link test.
use super::{
    Inventory, LIMIT,
    registry::{Entry, Snapshot, label},
};
use crate::kernel_registry::{
    Failure, Family, Identity, Result,
    linux::{self, Attribute, Branch, Type, check, identity, link},
};
use rustix::fs::Dir;
use std::fs::File;

struct Roots {
    sys: File,
    class: File,
    marks: [Identity; 2],
}

impl Roots {
    fn open() -> Result<Self> {
        let (sys, root) = linux::system()?;
        let class = linux::branch(&sys, Branch::Network)?;
        let marks = [root, identity(&class, Type::Directory, Some(root.fs))?];
        Ok(Self { sys, class, marks })
    }

    fn read_entry(&self, name: &str, live: &dyn Fn() -> bool) -> Result<(Entry, [File; 6])> {
        let mount = self.marks[0].fs;
        check(live)?;
        let (class, class_id, route) = link(&self.class, name, mount)?;
        let device = linux::device(&self.sys, &route, name, Family::Interface)?;
        let target_id = identity(&device, Type::Directory, Some(mount))?;
        let attribute = |kind| {
            check(live)?;
            linux::attribute(&device, kind, mount)
        };
        let (index, index_id, index_bytes) = attribute(Attribute::InterfaceIndex)?;
        let (kind, kind_id, kind_bytes) = attribute(Attribute::HardwareType)?;
        let (bits, bits_id, bits_bytes) = attribute(Attribute::Flags)?;
        let (state, state_id, state_bytes) = attribute(Attribute::OperationalState)?;
        if identity(&class, Type::Link, Some(mount))? != class_id
            || identity(&device, Type::Directory, Some(mount))? != target_id
            || identity(&index, Type::Attribute, Some(mount))? != index_id
            || identity(&kind, Type::Attribute, Some(mount))? != kind_id
            || identity(&bits, Type::Flags, Some(mount))? != bits_id
            || identity(&state, Type::Attribute, Some(mount))? != state_id
        {
            return Err(Failure::Changed);
        }
        let entry = Entry::checked(
            name,
            &route,
            [&index_bytes, &kind_bytes, &bits_bytes, &state_bytes],
            [class_id, target_id, index_id, kind_id, bits_id, state_id],
        )?;
        Ok((entry, [class, device, index, kind, bits, state]))
    }

    fn observe(
        &self,
        live: &dyn Fn() -> bool,
        mut pins: Option<&mut Vec<File>>,
    ) -> Result<Snapshot> {
        check(live)?;
        let mut shot = Snapshot::new(self.marks)?;
        let mut visited = 0;
        for entry in Dir::read_from(&self.class).map_err(|_| Failure::Unavailable)? {
            let entry = entry.map_err(|_| Failure::Changed)?;
            let raw = entry.file_name().to_bytes();
            if matches!(raw, b"." | b"..") {
                continue;
            }
            if visited >= LIMIT {
                return Err(Failure::Limit);
            }
            visited += 1;
            let (record, handles) = self.read_entry(label(raw)?, live)?;
            shot.insert(record)?;
            if let Some(ref mut pinned) = pins {
                pinned.extend(handles)
            }
        }
        check(live)?;
        if Roots::open()?.marks != self.marks {
            return Err(Failure::Changed);
        }
        Ok(shot)
    }
}

pub(super) fn read(live: &dyn Fn() -> bool) -> Result<Inventory> {
    check(live)?;
    let original = Roots::open()?;
    let mut pins = Vec::new();
    let first = original.observe(live, Some(&mut pins))?;
    check(live)?;
    // Pin the first set through comparison. The second pass needs
    // handles only for its current row. Busy hosts fail closed on EMFILE.
    let current = Roots::open()?;
    let second = current.observe(live, None)?;
    first.stable(&second, live)
}
