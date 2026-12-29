//! Verify a stable current-user inventory, including registration keys and
//! revision stamps. Only the distribution names survive projection.
use super::{Result, denied, unavailable};
use crate::orchestration::{executor::EphemeralSecretFilter, search_projection::restricted};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

pub(super) const MAX: u32 = 64;
pub(super) const MAX_BYTES: usize = 258;

#[derive(Default, PartialEq, Eq)]
pub(super) struct Index {
    pub revision: u64,
    pub entries: BTreeMap<Uuid, (u64, String)>,
}

pub(super) fn key(raw: &str) -> Result<Uuid> {
    let id = Uuid::parse_str(raw).map_err(|_| denied())?;
    if id.is_nil() || !raw.eq_ignore_ascii_case(&id.braced().to_string()) {
        return Err(denied());
    }
    Ok(id)
}

pub(super) fn decode(bytes: &[u8]) -> Result<String> {
    if bytes.len() < 4
        || bytes.len() > MAX_BYTES
        || !bytes.len().is_multiple_of(2)
        || !bytes.ends_with(&[0, 0])
    {
        return Err(denied());
    }
    let units = bytes[..bytes.len() - 2]
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .collect::<Vec<_>>();
    let value = String::from_utf16(&units).map_err(|_| denied())?;
    validate(&value)?;
    Ok(value)
}

fn validate(name: &str) -> Result<()> {
    if name.trim() != name
        || name.encode_utf16().count() > 128
        || !name.starts_with(char::is_alphanumeric)
        || name.ends_with('.')
        || name.contains("..")
        || !name
            .chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.' | ' '))
        || restricted(name, &EphemeralSecretFilter::new(0, vec![]))
    {
        return Err(denied());
    }
    Ok(())
}

pub(super) fn collect(
    check: &dyn Fn() -> Result<()>,
    mut observe: impl FnMut() -> Result<Index>,
    mut registered: impl FnMut(&str) -> Result<bool>,
) -> Result<Vec<String>> {
    check()?;
    let first = observe()?;
    if first.entries.len() > MAX as usize {
        return Err(unavailable());
    }
    let mut seen = BTreeSet::new();
    let mut names = Vec::new();
    for (_, name) in first.entries.values() {
        check()?;
        validate(name)?;
        if !seen.insert(name.to_lowercase()) || !registered(name)? {
            return Err(unavailable());
        }
        names.push(name.clone());
    }
    check()?;
    if first != observe()? {
        return Err(unavailable());
    }
    check()?;
    names.sort();
    Ok(names)
}
