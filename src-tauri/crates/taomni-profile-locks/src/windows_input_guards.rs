//! Only one selected file can be reopened with WRITE_DAC. Profile locks,
//! control files, other database families and both old copies are witnesses.
use super::*;

pub(super) fn record_active(
    root: &Root,
    entries: &Entries,
    volume: u32,
    inputs: bool,
    changed: Option<InputMember>,
    out: &mut Vec<u8>,
) -> io::Result<()> {
    if !inputs {
        if changed.is_some() {
            return Err(unsafe_object());
        }
        return guards::records(root, entries, volume, out);
    }
    let selected = changed.filter(|row| row.source == InputSource::Active);
    families::record(root, entries, volume, selected.map(|row| row.name), out)
}

fn location(journal: &mut Journal, target: InputMember) -> io::Result<(&Root, &mut Entries)> {
    if journal.mode != Inspection::Inputs || !target.shared_read || !MEMBERS.contains(&target.name)
    {
        return Err(unsafe_object());
    }
    let (parent, entries) = match target.source {
        InputSource::Active => (&journal.base.owner.profile.pin, &mut journal.base.controls),
        InputSource::Staged if target.name == MEMBERS[0] => {
            let (_, db) = journal.staging.as_mut().ok_or_else(unsafe_object)?;
            (&db.folder.pin, &mut db.entries)
        }
        _ => return Err(unsafe_object()),
    };
    Ok((parent, entries))
}

// Close only the approved file. Never clone its exclusive handle, and
// never hold an extra handle to the same data through another name.
pub(super) fn reopen(journal: &mut Journal, target: InputMember) -> io::Result<()> {
    let volume = journal.base.volume;
    let (parent, entries) = location(journal, target)?;
    let slot = entries.get_mut(target.name).ok_or_else(unsafe_object)?;
    let original = slot.take().ok_or_else(unsafe_object)?;
    if !original.proof.change || size(&original.file)? != target.bytes {
        return Err(unsafe_object());
    }
    drop(original.file);
    let file = parent
        .dir
        .open_child(target.name, READ | WRITE_DAC, 0, OPEN, None)?;
    let reopened = families::checked(parent, target.name, volume, file)?;
    if reopened.proof != original.proof {
        return Err(unsafe_object());
    }
    *slot = Some(reopened);
    Ok(())
}

pub(super) fn protect(journal: &mut Journal, target: InputMember) -> io::Result<()> {
    let (root, entries) = location(journal, target)?;
    let id = &root.dir.identity;
    let descriptor = Descriptor::from_sddl(&id.private_file_sddl())?;
    let entry = entries
        .get_mut(target.name)
        .and_then(Option::as_mut)
        .ok_or_else(unsafe_object)?;
    if !entry.proof.change || size(&entry.file)? != target.bytes {
        return Err(unsafe_object());
    }
    entry.proof.protect(id, &entry.file, false, &descriptor)
}
