//! The grouped plan is an independent privilege. Its one approval binds
//! an ordered, bounded list of original owner decisions, never library IDs.
use super::*;
use std::{collections::BTreeSet, marker::PhantomData};

const MAX: usize = 8;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Choice {
    pub profile_operation_id: String,
    pub public_name_only: bool,
}

pub(super) fn bounded<'de, T, D>(de: D) -> std::result::Result<Vec<T>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    struct Items<T>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for Items<T> {
        type Value = Vec<T>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("two through eight individual development profile decisions")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut rows = Vec::with_capacity(MAX);
            while let Some(item) = seq.next_element::<T>()? {
                if rows.len() == MAX {
                    return Err(serde::de::Error::custom("too many decisions"));
                }
                rows.push(item);
            }
            if rows.len() < 2 {
                return Err(serde::de::Error::custom("multiple decisions required"));
            }
            Ok(rows)
        }
    }
    de.deserialize_seq(Items::<T>(PhantomData))
}

pub(super) fn valid_ids(scope: Scope, ids: &[String]) -> bool {
    let size = match scope {
        Scope::PublicProfile => ids.len() == 1,
        Scope::PublicProfiles | Scope::PublicDirectory => (2..=MAX).contains(&ids.len()),
        _ => false,
    };
    size && ids.iter().all(|id| uuid(id)) && ids.iter().collect::<BTreeSet<_>>().len() == ids.len()
}

pub(super) fn proof(
    db: &Database,
    access: &Access,
    sources: &[Grant],
    entries: &[Entry],
    ticket: &str,
    context: &str,
    salt: &[u8; 16],
) -> Result<[u8; 32]> {
    if sources.len() != entries.len() || !entries.iter().all(eligible) {
        return Err(denied());
    }
    if access.scope == Scope::PublicProfile {
        let ([grant], [entry]) = (sources, entries) else {
            return Err(denied());
        };
        return super::input::commitment(access, grant, entry, ticket, context, salt);
    }
    if !matches!(access.scope, Scope::PublicProfiles | Scope::PublicDirectory)
        || !(2..=MAX).contains(&sources.len())
    {
        return Err(denied());
    }
    let mut operations = BTreeSet::new();
    let mut identities = BTreeSet::new();
    let mut labels = BTreeSet::new();
    for (grant, entry) in sources.iter().zip(entries) {
        // A second label could disclose the first profile's endpoint.
        // A duplicate display name would also be ambiguous to the Worker.
        if !operations.insert(&grant.operation)
            || !identities.insert(&grant.session)
            || !labels.insert(entry.label.to_ascii_lowercase())
            || entries
                .iter()
                .any(|peer| entry.label.contains(&peer.port.to_string()))
            || !db.unique_display(entry)?
        {
            return Err(denied());
        }
    }
    let bytes = Zeroizing::new(
        serde_json::to_vec(&(
            &access.generation,
            &access.run,
            &access.task,
            &access.dispatch,
            access.epoch,
            access.vault,
            &access.agent,
            access.deadline,
            access.scope.action(),
            sources,
            entries,
            ticket,
            context,
        ))
        .map_err(|_| denied())?,
    );
    let mut hasher = Sha256::new();
    hasher.update(b"taomni.public-development-sessions.v1\0");
    hasher.update(salt);
    hasher.update(bytes.as_slice());
    Ok(hasher.finalize().into())
}

pub(super) fn visible(
    access: &Access,
    context: &str,
    ticket: &str,
    expires: i64,
    grants: &[Grant],
    names: &[String],
) -> Result<String> {
    if access.scope != Scope::PublicProfiles
        || grants.len() != names.len()
        || !(2..=MAX).contains(&grants.len())
    {
        return Err(denied());
    }
    let rows = grants
        .iter()
        .zip(names)
        .map(|(g, name)| (&g.operation, name, "Browser", true, false))
        .collect::<Vec<_>>();
    digest(&(
        "public-development-names-v1",
        &access.generation,
        &access.run,
        &access.task,
        &access.dispatch,
        &access.agent,
        context,
        ticket,
        expires,
        rows,
    ))
}
