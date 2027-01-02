//! Snapshot access to a directory of numbers only. No journal, file
//! contents, ownership map, hash of a numbered file or repair authority.
use super::*;
use crate::committed_journal::retained::{inventory_drive, inventory_state};
use crate::restore_parent::Members;

fn controls(path: &Path, pins: &Pins, generation: &str) -> io::Result<Vec<u8>> {
    let owner = &pins.owner;
    owner.check()?;
    if pins.controls[JOURNAL].is_some()
        || pins.controls[INTENT].is_some()
        || present(&path.join(STAGED))?
        || present(&path.join(MIGRATION))? != pins.migration.is_some()
    {
        return Err(unsafe_object());
    }
    let mut out = Vec::new();
    append_entry(&mut out, ".", Some(&owner.profile.proof));
    stamp(&mut out, &owner.profile.pin.dir.handle)?;
    records(&owner.profile.pin, &pins.controls, pins.volume, &mut out)?;
    pins.locks.record(owner, pins.volume, &mut out)?;
    if let Some(migration) = &pins.migration {
        migration.record(owner, pins.volume, &mut out)?;
    }
    // This fixed control is the only document read. A live generation
    // check cannot attest that the unlabelled files belong to it.
    let state = document(item(&pins.controls, PROFILE_STATE)?, STATE_LIMIT)?;
    if !inventory_state(&state, generation) {
        return Err(unsafe_object());
    }
    out.extend_from_slice(&Sha256::digest(state.as_slice()));
    Ok(out)
}

fn numbers(path: &Path) -> io::Result<BTreeSet<u32>> {
    let mut names = Members::default();
    for entry in std::fs::read_dir(path)? {
        let name = entry?.file_name();
        names
            .add(name.to_str().ok_or_else(unsafe_object)?)
            .ok_or_else(unsafe_object)?;
    }
    names.unattributed().ok_or_else(unsafe_object)
}

fn directory(outer: &Outer, pins: &Pins, id: &str, region: &Region) -> io::Result<Vec<u8>> {
    outer.check(&pins.owner)?;
    if outer.volume != pins.volume
        || outer.backups.proof.change
        || !candidates(outer, &|| true)?.contains(id)
    {
        return Err(unsafe_object());
    }
    let mut out = Vec::new();
    note(&outer.backups, &pins.owner, BACKUPS, pins.volume, &mut out)?;
    region.record(&pins.owner, pins.volume, &mut out)?;
    Ok(out)
}

fn witnesses(pins: &Pins, entries: &BTreeMap<u32, Entry>) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    for (ordinal, entry) in entries {
        let name = ordinal.to_string();
        if named(&entry.file, false, &name)?.volume_serial_number != pins.volume {
            return Err(unsafe_object());
        }
        entry.proof.verify(
            &pins.owner.profile.pin.dir.identity,
            &entry.file,
            false,
            Role::Target,
        )?;
        append_entry(&mut out, &name, Some(&entry.proof));
        stamp(&mut out, &entry.file)?;
    }
    Ok(out)
}

/// The boolean on each original number denotes an observed read-sharing
/// ACL only. It is not a proposed change. There is no approval callback.
pub fn inspect_unattributed_numbers(
    path: &Path,
    id: &str,
    generation: &str,
) -> io::Result<Vec<(u32, bool)>> {
    let letter = inventory_drive(path.to_str().ok_or_else(unsafe_object)?, id, generation)
        .ok_or_else(unsafe_object)?;
    let drive = [u16::from(letter), b':' as u16, b'\\' as u16, 0];
    // SAFETY: drive is a NUL-terminated local drive root. Refuse mapped
    // drives before trying to open any ancestor of the supplied profile.
    if !matches!(unsafe { GetDriveTypeW(drive.as_ptr()) }, 2 | 3 | 6) {
        return Err(unsafe_object());
    }
    let pins = Pins::open(path, false)?;
    let baseline = controls(path, &pins, generation)?;
    let outer = Outer::open(path, &pins.owner)?.ok_or_else(unsafe_object)?;
    if outer.backups.proof.change || !candidates(&outer, &|| true)?.contains(id) {
        return Err(unsafe_object());
    }
    let saved = Region::open(outer.path.join(format!("restore-{id}")), [], pins.volume)?;
    let folders = directory(&outer, &pins, id, &saved)?;
    let mut entries = BTreeMap::new();
    for n in numbers(&saved.path)? {
        // Reuse the exclusive read pin with no WRITE_DAC. Role::Target
        // rejects any writable sharing, admitting only recognized DACLs.
        entries.insert(
            n,
            numbered(&saved.folder, pins.volume, n, Role::Target, false)?,
        );
    }
    let original = witnesses(&pins, &entries)?;
    if !numbers(&saved.path)?.iter().eq(entries.keys())
        || original != witnesses(&pins, &entries)?
        || folders != directory(&outer, &pins, id, &saved)?
        || baseline != controls(path, &pins, generation)?
    {
        return Err(unsafe_object());
    }
    Ok(entries
        .iter()
        .map(|(&n, item)| (n, item.proof.change))
        .collect())
}
