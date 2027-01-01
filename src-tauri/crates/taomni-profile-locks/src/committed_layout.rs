//! Common destination and ordinal checks. The caller supplies the generation
//! independently, either from pinned live state or a separate commit record.
use super::*;

pub(super) fn roles(
    profile: &Path,
    generation: &str,
    journal: Journal,
    committed: bool,
    archive: Option<(Staged, Vec<&'static str>)>,
) -> Option<Plan> {
    // These digests belong to the committing app's cleanup. Validate
    // the shape but never grant a repair, infer an archive or authorize
    // a missing object from the new field.
    if let Some(objects) = &journal.staged_objects_v1
        && (!committed
            || objects.len() != journal.entries.len() / 4 + 2
            || !(3..=5).contains(&objects.len())
            || objects
                .iter()
                .enumerate()
                .any(|(i, key)| !digest(key) || objects[..i].contains(key)))
    {
        return None;
    }
    let rotation = journal.agent_copies;
    let id = rotation.directory.strip_prefix("restore-")?;
    if journal.committed != committed
        || !journal.plugin_owners.is_empty()
        || !valid_id(id)
        || generation != journal.profile_generation
        || !valid_id(generation)
        || rotation.previous.iter().flatten().any(|v| !digest(v))
        || (rotation.previous[0].is_none() && rotation.previous.iter().any(Option::is_some))
    {
        return None;
    }
    // The producer numbers the sorted BTreeSet of *all* destinations
    // before testing existence. It does not number the MEMBERS array.
    let mut destinations = BTreeSet::new();
    let closed = archive.is_none();
    let (stage, order) = if let Some((stage, order)) = archive {
        for family in [MEMBERS, SESSION, NOTES] {
            if stage.contains_key(family[0]) {
                destinations.extend(family);
            }
        }
        (stage, order)
    } else {
        // Never invent staging hashes or reconstruct the removed manifest.
        // The journal itself fixes all expected paths and skipped slots.
        let count = match journal.entries.len() {
            4 => 1,
            8 => 2,
            12 => 3,
            _ => return None,
        };
        for family in [MEMBERS, SESSION, NOTES].into_iter().take(count) {
            destinations.extend(family);
        }
        if !committed {
            return None;
        }
        (Staged::new(), vec![])
    };
    if destinations.len() != journal.entries.len() {
        return None;
    }
    let mandatory = [MEMBERS[0], SESSION[0], NOTES[0]]
        .into_iter()
        .filter(|name| destinations.contains(*name))
        .collect::<Vec<_>>();
    let directory = profile.join("backups").join(&rotation.directory);
    let mut present = BTreeSet::new();
    let mut numbered = BTreeMap::new();
    for (ordinal, (name, item)) in destinations.into_iter().zip(journal.entries).enumerate() {
        if !same(&item.path, &profile.join(name))
            || !same(&item.saved, &directory.join(ordinal.to_string()))
            || item.existed != item.saved_sha256.is_some()
        {
            return None;
        }
        if let Some(sha256) = item.saved_sha256 {
            if !digest(&sha256) {
                return None;
            }
            present.insert(name);
            numbered.insert(ordinal as u32, Saved { name, sha256 });
        }
    }
    // The uncommitted mode admits only families with a saved primary.
    // Complete absence cannot attest which version a restore would replace.
    if ((!committed || closed) && mandatory.iter().any(|name| !present.contains(*name)))
        || !present.contains(MEMBERS[0])
        || [SESSION, NOTES].into_iter().any(|family| {
            !present.contains(family[0]) && family[1..].iter().any(|name| present.contains(name))
        })
    {
        return None;
    }
    Some(Plan {
        id: id.to_owned(),
        stage,
        replacement_order: if committed { vec![] } else { order },
        previous: rotation.previous,
        numbered,
    })
}
