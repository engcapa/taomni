//! A single read-only comparison of two to four independently selected
//! members. Only a completely verified stream can produce a report.
use super::{
    CONTROL_LIMIT, LIMIT, MEMBERS, RetainedCopyError, RetainedMemberCopy, check_body, compare,
    length, read_digest, verified_plan,
};
use sha2::{Digest, Sha256};
use std::io::Read;
use zeroize::Zeroizing;

/// Read one LF-terminated journal byte count and exactly that original
/// journal. Next, each selected member has four ASCII lines, each with LF:
/// ordinal, independently linked commit digest, member digest and byte count.
/// Only after all evidence matches may the consecutive copy bytes begin.
/// Empty sidecars have a header and zero payload. Require EOF after the set.
pub fn inspect_retained_copy_set(
    input: impl Read,
    commit: [u8; 32],
    generation: &str,
    id: &str,
    selected: &[(u32, &str)],
) -> Result<Vec<RetainedMemberCopy>, RetainedCopyError> {
    if !(2..=4).contains(&selected.len()) {
        return Err(RetainedCopyError::Evidence);
    }
    inspect_linked(input, commit, generation, id, selected)
}

/// A separate single-member comparison using the linked-record framing,
/// not the original digest-only single-copy stream. A caller must already
/// possess the independently retained exact original journal and commit,
/// plus that member's original ordinal, linked commit and digest record.
/// This validates their relationship and the one offline byte copy, never
/// the origin of those supplied materials or the live profile.
pub fn inspect_retained_linked_copy(
    input: impl Read,
    commit: [u8; 32],
    generation: &str,
    id: &str,
    ordinal: u32,
    name: &str,
) -> Result<RetainedMemberCopy, RetainedCopyError> {
    let selection = [(ordinal, name)];
    let [copy]: [RetainedMemberCopy; 1] =
        inspect_linked(input, commit, generation, id, &selection)?
            .try_into()
            .map_err(|_| RetainedCopyError::Evidence)?;
    Ok(copy)
}

fn inspect_linked(
    mut input: impl Read,
    commit: [u8; 32],
    generation: &str,
    id: &str,
    selected: &[(u32, &str)],
) -> Result<Vec<RetainedMemberCopy>, RetainedCopyError> {
    use RetainedCopyError::{Content, Evidence, Stream};
    if !(1..=4).contains(&selected.len())
        || selected
            .iter()
            .any(|(n, _)| *n > 7 || *n / 4 != selected[0].0 / 4)
        || selected.windows(2).any(|pair| pair[0].0 >= pair[1].0)
        || id == generation
        || commit == [0; 32]
    {
        return Err(Evidence);
    }
    let journal_bytes = length(&mut input, CONTROL_LIMIT as u64)?;
    if journal_bytes == 0 {
        return Err(Stream);
    }
    let mut raw = Zeroizing::new(vec![0u8; journal_bytes as usize]);
    input.read_exact(&mut raw).map_err(|_| Stream)?;
    let plan = verified_plan(&raw, commit, Sha256::digest(&raw[..]).into(), generation)
        .map_err(|_| Evidence)?;
    if plan.id != id {
        return Err(Evidence);
    }

    let expected = hex::encode(commit);
    let mut header = Zeroizing::new([0u8; 65]);
    let mut sizes = Vec::with_capacity(selected.len());
    let mut copies = Vec::with_capacity(selected.len());
    for &(ordinal, name) in selected {
        let number = length(&mut input, 7)?;
        let linked_commit = read_digest(&mut input, &mut header).map_err(|_| Stream)?;
        if number != u64::from(ordinal) || linked_commit.0 != expected {
            return Err(Evidence);
        }
        let digest = read_digest(&mut input, &mut header).map_err(|_| Stream)?;
        let member = compare(&plan, id, ordinal, name, digest).map_err(|_| Evidence)?;
        let size = length(&mut input, LIMIT)?;
        if size == 0 && member.name == MEMBERS[0] {
            return Err(Stream);
        }
        copies.push(RetainedMemberCopy {
            member,
            empty: size == 0,
        });
        sizes.push(size);
    }

    // Expose a bounded reader to the existing exact single-copy verifier.
    // Its EOF is only the segment boundary. The outer EOF is independent.
    for (copy, size) in copies.iter().zip(sizes) {
        let record = plan.numbered.get(&copy.member.ordinal).ok_or(Evidence)?;
        check_body(&mut input.by_ref().take(size), size, &record.sha256)?;
    }
    let mut extra = Zeroizing::new([0u8]);
    if !matches!(input.read(&mut extra[..]), Ok(0)) {
        return Err(Content);
    }
    Ok(copies)
}

#[cfg(test)]
#[path = "retained_copy_set_tests.rs"]
mod tests;
