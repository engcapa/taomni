//! Linux sysfs inventory. All names originate from a pinned kernel directory.
//! Never open a tty, inspect payloads or invoke a serial client.
use super::{
    Failure, Inventory, LIMIT,
    registry::{Port, Result, Snapshot, Witness, device_number},
};
use crate::kernel_registry::{
    Family, Identity,
    linux::{self, Attribute, Branch, Type, check, identity, link},
};
use rustix::fs::Dir;
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fs::File};

const ENTRY_LIMIT: usize = 1024;
struct Roots {
    sys: File,
    tty: File,
    map: File,
    marks: [Identity; 3],
}
impl Roots {
    fn open() -> Result<Self> {
        let (sys, root) = linux::system()?;
        let tty = linux::branch(&sys, Branch::Tty)?;
        let map = linux::branch(&sys, Branch::DeviceNumbers)?;
        let marks = [
            root,
            identity(&tty, Type::Directory, Some(root.fs))?,
            identity(&map, Type::Directory, Some(root.fs))?,
        ];
        Ok(Self {
            sys,
            tty,
            map,
            marks,
        })
    }

    fn ports(&self, live: &dyn Fn() -> bool) -> Result<BTreeSet<Port>> {
        let mut ports = BTreeSet::new();
        let mut visited = 0;
        for entry in Dir::read_from(&self.tty).map_err(|_| Failure::Unavailable)? {
            let entry = entry.map_err(|_| Failure::Changed)?;
            let name = entry.file_name().to_bytes();
            if matches!(name, b"." | b"..") {
                continue;
            }
            visited += 1;
            if visited > ENTRY_LIMIT {
                return Err(Failure::Limit);
            }
            if visited % 16 == 1 {
                check(live)?;
            }
            if let Some(port) = Port::parse(name)? {
                if !ports.insert(port) {
                    return Err(Failure::Changed);
                }
                if ports.len() > LIMIT {
                    return Err(Failure::Limit);
                }
            }
        }
        if visited == 0 {
            return Err(Failure::Unavailable);
        }
        Ok(ports)
    }

    fn witness(
        &self,
        port: Port,
        live: &dyn Fn() -> bool,
        pins: &mut Vec<File>,
    ) -> Result<Witness> {
        let name = port.name();
        let mount = self.marks[0].fs;
        let (class, class_link, route) = link(&self.tty, &name, mount)?;
        let object = linux::device(&self.sys, &route, &name, Family::Serial)?;
        let target = identity(&object, Type::Directory, Some(mount))?;
        // This fixed sysfs dev attribute is the only regular file read.
        // Never resolve a /dev path or attempt to open the registered device.
        check(live)?;
        let (dev, dev_file, bytes) = linux::attribute(&object, Attribute::DeviceNumberPair, mount)?;
        let node = device_number(&bytes)?;
        let key = format!("{}:{}", node.0, node.1);
        let (peer, device_link, other) = link(&self.map, &key, mount)?;
        if route != other
            || identity(&object, Type::Directory, Some(mount))? != target
            || identity(&dev, Type::Attribute, Some(mount))? != dev_file
            || identity(&class, Type::Link, Some(mount))? != class_link
            || identity(&peer, Type::Link, Some(mount))? != device_link
        {
            return Err(Failure::Changed);
        }
        let route = Sha256::digest(&route).into();
        pins.extend([class, object, dev, peer]);
        Ok(Witness {
            node,
            route,
            class_link,
            target,
            dev_file,
            device_link,
        })
    }
}

struct Observed {
    source: Snapshot,
    // Keep inode identities live until the second, independent walk finishes.
    _roots: Roots,
    _pins: Vec<File>,
}

fn observe(live: &dyn Fn() -> bool) -> Result<Observed> {
    check(live)?;
    let root = Roots::open()?;
    let mut source = Snapshot::new(root.marks);
    let mut pins = Vec::new();
    for port in root.ports(live)? {
        check(live)?;
        source.insert(port, root.witness(port, live, &mut pins)?)?;
    }
    check(live)?;
    if Roots::open()?.marks != root.marks {
        return Err(Failure::Changed);
    }
    Ok(Observed {
        source,
        _roots: root,
        _pins: pins,
    })
}

pub(super) fn read(live: &dyn Fn() -> bool) -> Result<Inventory> {
    let first = observe(live)?;
    let second = observe(live)?;
    first.source.stable(&second.source, live)
}
