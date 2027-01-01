//! A bounded, ordered list inside the current issuer's signed payload.
//! Entries carry no keys or routing data. Only the original issuer can
//! authenticate the enclosed bytes at the locally witnessed time.
use super::{Manifest, Observation, OrchestrationError, Refresh, invalid};
use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use std::fmt;

const MAX_RECEIPTS: usize = 32;

#[derive(Default)]
pub(in super::super) struct Batch(Vec<Entry>);

#[derive(serde::Deserialize)]
#[serde(remote = "Self", deny_unknown_fields)]
struct Entry {
    issuer: String,
    sequence: i64,
    envelope: String,
}

// Require objects with named fields, never positional tuples.
impl<'de> Deserialize<'de> for Entry {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        struct Object;
        impl<'de> Visitor<'de> for Object {
            type Value = Entry;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("an archived price receipt")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Entry, A::Error> {
                Entry::deserialize(de::value::MapAccessDeserializer::new(map))
            }
        }
        de.deserialize_map(Object)
    }
}

impl<'de> Deserialize<'de> for Batch {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        struct List;
        impl<'de> Visitor<'de> for List {
            type Value = Batch;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a nonempty bounded list of archived receipts")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Batch, A::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = seq.next_element::<Entry>()? {
                    if entries.len() == MAX_RECEIPTS || entry.envelope.is_empty() {
                        return Err(de::Error::custom("invalid receipt batch"));
                    }
                    entries.push(entry);
                }
                if entries.is_empty() {
                    return Err(de::Error::invalid_length(0, &self));
                }
                Ok(Batch(entries))
            }
        }
        de.deserialize_seq(List)
    }
}

impl Batch {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn apply(
        &self,
        refresh: &mut Refresh<'_>,
        current: &Manifest,
    ) -> Result<(), OrchestrationError> {
        let mut last = None;
        for entry in &self.0 {
            let rank = refresh
                .policy
                .archive_rank(&entry.issuer, entry.sequence, refresh.now)?;
            let position = (rank, entry.sequence);
            if last.is_some_and(|previous| previous >= position)
                || (entry.issuer == current.issuer && entry.sequence >= current.sequence)
            {
                return Err(invalid());
            }
            if let Observation::Unseen =
                refresh.recover(&entry.issuer, entry.sequence, &entry.envelope)?
            {
                refresh
                    .policy
                    .check_unseen(rank, entry.sequence, &entry.envelope)?;
            }
            last = Some(position);
        }
        Ok(())
    }
}
