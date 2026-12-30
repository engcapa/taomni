//! A committed restore with independent records can inspect both
//! generations without asking for WRITE_DAC on either generation.
use super::*;

pub(super) fn pin(
    mode: Inspection,
    path: PathBuf,
    names: impl IntoIterator<Item = &'static str>,
    volume: u32,
) -> io::Result<Region> {
    if mode != Inspection::Copies {
        return Region::open(path, names, volume);
    }
    let mut region = Region::open(path, [], volume)?;
    for name in names {
        let file = match region.folder.pin.dir.open_child(name, READ, 0, OPEN, None) {
            Ok(file) => Some(checked(&region, name, volume, file)?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        if region.entries.insert(name, file).is_some() {
            return Err(unsafe_object());
        }
    }
    Ok(region)
}

fn checked(region: &Region, name: &str, volume: u32, file: File) -> io::Result<Entry> {
    if named(&file, false, name)?.volume_serial_number != volume {
        return Err(unsafe_object());
    }
    let id = &region.folder.pin.dir.identity;
    let proof = Evidence::read(id, &file, false, permitted(name))?;
    Ok(Entry { file, proof })
}

pub(super) fn snapshot(
    journal: &Journal,
    region: &Region,
    family: CopyFamily,
    changed: Option<CopyMember>,
    out: &mut Vec<u8>,
) -> io::Result<()> {
    let base = &journal.base;
    if journal.mode != Inspection::Copies {
        return region.check(base, out);
    }
    let name = match family {
        CopyFamily::Previous => PREVIOUS,
        CopyFamily::Rolling => ROLLING,
    };
    note(&region.folder, &base.owner, name, base.volume, out)?;
    let id = &region.folder.pin.dir.identity;
    for (&name, entry) in &region.entries {
        let Some(entry) = entry else {
            // An absent just-created object cannot be skipped by an
            // earlier directory listing. This probe never requests writes.
            match region.folder.pin.dir.open_child(name, READ, 0, OPEN, None) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                _ => return Err(unsafe_object()),
            }
            append_entry(out, name, None);
            continue;
        };
        if named(&entry.file, false, name)?.volume_serial_number != base.volume {
            return Err(unsafe_object());
        }
        entry
            .proof
            .verify(id, &entry.file, false, permitted(name))?;
        if changed.is_some_and(|v| v.matches(family, name)) {
            out.extend_from_slice(name.as_bytes());
            out.push(0);
            out.extend_from_slice(&entry.proof.object);
        } else {
            append_entry(out, name, Some(&entry.proof));
            stamp(out, &entry.file)?;
        }
    }
    Ok(())
}

fn selected(journal: &mut Journal, target: CopyMember) -> io::Result<&mut Region> {
    if journal.mode != Inspection::Copies || !target.shared_read || !MEMBERS.contains(&target.name)
    {
        return Err(unsafe_object());
    }
    match target.family {
        CopyFamily::Previous => journal.previous.as_mut().ok_or_else(unsafe_object),
        CopyFamily::Rolling => Ok(&mut journal.rolling),
    }
}

// Called only with a concrete member from the verified rotation order.
// Every other file, both containers and the original package stay pinned.
pub(super) fn reopen(journal: &mut Journal, target: CopyMember) -> io::Result<()> {
    let volume = journal.base.volume;
    let region = selected(journal, target)?;
    let old = region
        .entries
        .get_mut(target.name)
        .and_then(Option::take)
        .ok_or_else(unsafe_object)?;
    if !old.proof.change || size(&old.file)? != target.bytes {
        return Err(unsafe_object());
    }
    drop(old.file);
    let file = region
        .folder
        .pin
        .dir
        .open_child(target.name, READ | WRITE_DAC, 0, OPEN, None)?;
    let new = checked(region, target.name, volume, file)?;
    if old.proof != new.proof {
        return Err(unsafe_object());
    }
    region.entries.insert(target.name, Some(new));
    Ok(())
}

pub(super) fn protect(journal: &mut Journal, target: CopyMember) -> io::Result<()> {
    let region = selected(journal, target)?;
    let id = &region.folder.pin.dir.identity;
    let descriptor = Descriptor::from_sddl(&id.private_file_sddl())?;
    let entry = region
        .entries
        .get_mut(target.name)
        .and_then(Option::as_mut)
        .ok_or_else(unsafe_object)?;
    if !entry.proof.change || size(&entry.file)? != target.bytes {
        return Err(unsafe_object());
    }
    entry.proof.protect(id, &entry.file, false, &descriptor)
}
