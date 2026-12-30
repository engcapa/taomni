//! Only the complete, ordered sequence already present on the live
//! transport can be reused or extended. Legacy actions describe at most
//! one file and cannot silently carry earlier material forward.
use super::{ApprovalSet, Consent, Known, Result, denied};
use serde::{Deserialize, Deserializer, de};
use std::fmt;

// Questions are turns 2..=8. At most six can precede a new question.
const MAX_PRIOR: usize = 6;

pub(in crate::orchestration) struct Prior<const ALLOW_EMPTY: bool = false>(Vec<Known>);

impl<const ALLOW_EMPTY: bool> Prior<ALLOW_EMPTY> {
    pub(in crate::orchestration) fn matches(&self, expected: &[Known]) -> bool {
        self.0.as_slice() == expected && (ALLOW_EMPTY || !expected.is_empty())
    }
}

impl<'de, const ALLOW_EMPTY: bool> Deserialize<'de> for Prior<ALLOW_EMPTY> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct List<const EMPTY: bool>;
        impl<'de, const EMPTY: bool> de::Visitor<'de> for List<EMPTY> {
            type Value = Prior<EMPTY>;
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
                if !EMPTY && list.is_empty() {
                    return Err(de::Error::invalid_length(0, &self));
                }
                Ok(Prior(list))
            }
        }
        d.deserialize_seq(List::<ALLOW_EMPTY>)
    }
}

impl Known {
    pub(in crate::orchestration) fn from_turn(&self, epoch: i64) -> bool {
        self.turn == epoch
    }
}

impl Consent {
    /// Some sends a fresh approved selection. None keeps all previously
    /// released versions in place without reopening any of their paths.
    pub(in crate::orchestration) fn selection(
        &self,
        prior: &[Known],
        reviewed_workspaces: bool,
    ) -> Result<Option<(&Known, ApprovalSet<'_>)>> {
        let has_workspace =
            prior.iter().any(|item| item.files.is_some()) || matches!(self, Self::Workspace { .. });
        if reviewed_workspaces != has_workspace {
            return Err(denied());
        }
        match self {
            Self::Workspace {
                known,
                added,
                entries,
                confirmed: true,
            } if known.matches(prior)
                && added.files.is_some()
                && prior
                    .iter()
                    .all(|old| old.turn < added.turn && old.release != added.release) =>
            {
                Ok(Some((added, ApprovalSet::Workspace(entries))))
            }
            Self::Add {
                added,
                digest,
                confirmed: true,
            } if prior.is_empty() && added.files.is_none() => {
                Ok(Some((added, ApprovalSet::Single(digest))))
            }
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
                && added.files.is_none()
                && prior
                    .iter()
                    .all(|old| old.turn < added.turn && old.release != added.release) =>
            {
                Ok(Some((added, ApprovalSet::Single(digest))))
            }
            Self::ReuseAll {
                known,
                confirmed: true,
            } if prior.len() > 1 && known.matches(prior) => Ok(None),
            _ => Err(denied()),
        }
    }
}
