//! Pure immutable review input for per-identity, time-bounded privacy cleanup.
//! An "all identities" selection is an explicit finite set, never a wildcard.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
#[derive(Debug, Copy, Clone, PartialEq, Eq, Ord, PartialOrd, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Category {
    History,
    Cookies,
    Cache,
    DownloadRecords,
    SitePermissions,
    Restore,
    ExternalApps,
    ProjectGrants,
}
impl Category {
    pub fn native(self) -> bool {
        matches!(self, Self::Cookies | Self::Cache)
    }
}
#[derive(Debug, Copy, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Range {
    Hour,
    Day,
    Week,
    Month,
    All,
}
#[derive(Debug, Clone, PartialEq, Eq, Ord, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Pair {
    pub identity_id: String,
    pub category: Category,
}
#[derive(Debug, Clone)]
pub struct Frozen {
    pub generation: String,
    pub revision: u64,
    pub range: Range,
    pub since: u64,
    pub until: u64,
    pub pairs: Vec<Pair>,
    pub broader: bool,
}
impl Frozen {
    pub fn new(
        generation: String,
        revision: u64,
        visible: &[String],
        ids: Vec<String>,
        categories: Vec<Category>,
        range: Range,
        now: u64,
    ) -> Result<Self, &'static str> {
        if ids.is_empty() || ids.len() > 128 || categories.is_empty() || categories.len() > 8 {
            return Err("clear-selection");
        }
        let count = ids.len();
        let ids = ids.into_iter().collect::<BTreeSet<_>>();
        if ids.len() != count || ids.iter().any(|id| !visible.contains(id)) {
            return Err("clear-identities");
        }
        let count = categories.len();
        let cats = categories.into_iter().collect::<BTreeSet<_>>();
        if cats.len() != count {
            return Err("clear-categories");
        }
        let broader = cats.iter().any(|c| c.native())
            && (range != Range::All
                || !(cats.contains(&Category::Cookies) && cats.contains(&Category::Cache)));
        let hours = match range {
            Range::Hour => 1,
            Range::Day => 24,
            Range::Week => 168,
            Range::Month => 720,
            Range::All => 0,
        };
        let since = if hours == 0 {
            0
        } else {
            now.saturating_sub(hours * 3600_000)
        };
        let pairs = ids
            .into_iter()
            .flat_map(|id| {
                cats.iter().map(move |c| Pair {
                    identity_id: id.clone(),
                    category: *c,
                })
            })
            .collect();
        Ok(Self {
            generation,
            revision,
            range,
            since,
            until: now,
            pairs,
            broader,
        })
    }
    pub fn failed_only(&self, failed: &[Pair]) -> Option<Self> {
        let mut next = self.clone();
        next.pairs.retain(|p| failed.contains(p));
        next.broader &= next.pairs.iter().any(|p| p.category.native());
        (!next.pairs.is_empty()).then_some(next)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frozen_set_rejects_unknown_owners_and_does_not_expand_on_retry() {
        let ids = vec!["a".into(), "b".into()];
        let make = |v, c, r| Frozen::new("g".into(), 4, &ids, v, c, r, 50_000_000);
        assert!(make(vec!["private".into()], vec![Category::History], Range::All).is_err());
        assert!(
            make(
                vec!["a".into(), "a".into()],
                vec![Category::History],
                Range::All
            )
            .is_err()
        );
        let f = make(
            ids.clone(),
            vec![Category::Cookies, Category::History],
            Range::Hour,
        )
        .unwrap();
        assert_eq!(f.pairs.len(), 4);
        assert_eq!(f.since, 46_400_000);
        assert!(f.broader);
        let keep = Pair {
            identity_id: "b".into(),
            category: Category::History,
        };
        let retry = f
            .failed_only(&[
                Pair {
                    identity_id: "new".into(),
                    category: Category::History,
                },
                keep.clone(),
            ])
            .unwrap();
        assert_eq!(retry.pairs, vec![keep]);
        assert!(!retry.broader);
        assert_eq!(retry.until, f.until);
        assert!(
            !make(
                ids.clone(),
                vec![Category::Cookies, Category::Cache],
                Range::All
            )
            .unwrap()
            .broader
        );
    }
}
