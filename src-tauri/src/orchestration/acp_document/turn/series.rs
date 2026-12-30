//! Only the complete, ordered sequence already present on the live
//! transport can be reused or extended. Legacy actions describe at most
//! one file and cannot silently carry earlier material forward.
use super::{Consent, Known, Result, denied};
use serde::{Deserialize, Deserializer, de};
use std::fmt;

// Questions are turns 2..=8. At most six can precede a new question.
const MAX_PRIOR: usize = 6;

pub(in crate::orchestration) struct Prior(Vec<Known>);

impl Prior {
    pub(in crate::orchestration) fn matches(&self, expected: &[Known]) -> bool {
        self.0.as_slice() == expected && !expected.is_empty()
    }
}

impl<'de> Deserialize<'de> for Prior {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct List;
        impl<'de> de::Visitor<'de> for List {
            type Value = Prior;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an ordered list of earlier public file receipts")
            }
            fn visit_seq<S: de::SeqAccess<'de>>(
                self,
                mut seq: S,
            ) -> std::result::Result<Self::Value, S::Error> {
                let mut list = Vec::new();
                while let Some(item) = seq.next_element::<Known>()? {
                    if list.len() == MAX_PRIOR {
                        return Err(de::Error::invalid_length(MAX_PRIOR + 1, &self));
                    }
                    list.push(item);
                }
                if list.is_empty() {
                    return Err(de::Error::invalid_length(0, &self));
                }
                Ok(Prior(list))
            }
        }
        d.deserialize_seq(List)
    }
}

impl Known {
    pub(in crate::orchestration) fn from_turn(&self, epoch: i64) -> bool {
        self.turn == epoch
    }
}

impl Consent {
    /// Some selects exactly one new source. None keeps all previously
    /// released versions in place without reopening any of their paths.
    pub(in crate::orchestration) fn selection(
        &self,
        prior: &[Known],
    ) -> Result<Option<(&Known, &str)>> {
        match self {
            Self::Add {
                added,
                digest,
                confirmed: true,
            } if prior.is_empty() => Ok(Some((added, digest))),
            Self::Reuse {
                added,
                confirmed: true,
            } if prior == std::slice::from_ref(added) => Ok(None),
            Self::Extend {
                known,
                added,
                digest,
                confirmed: true,
            } if known.matches(prior)
                && prior
                    .iter()
                    .all(|old| old.turn < added.turn && old.release != added.release) =>
            {
                Ok(Some((added, digest)))
            }
            Self::ReuseAll {
                known,
                confirmed: true,
            } if prior.len() > 1 && known.matches(prior) => Ok(None),
            _ => Err(denied()),
        }
    }
}
