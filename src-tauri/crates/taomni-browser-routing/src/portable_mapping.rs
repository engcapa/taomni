//! Allocate distinct ordinary IDs for archive relationships. A retired target
//! gets a distinct unavailable ID and can never silently become the default.
use super::portable::Profile;
use std::collections::{BTreeMap, BTreeSet};

pub fn sources(p: &Profile) -> BTreeSet<&str> {
    p.identities
        .iter()
        .map(|v| v.id.as_str())
        .chain(p.unavailable_targets.iter().map(String::as_str))
        .collect()
}
pub fn validate(p: &Profile, map: &BTreeMap<String, String>) -> Result<(), &'static str> {
    let old = sources(p);
    if map.keys().map(String::as_str).collect::<BTreeSet<_>>() != old {
        return Err("browser-restore-mapping");
    }
    let mut used = BTreeSet::new();
    for new in map.values() {
        let Some(tail) = new.strip_prefix("idn-") else {
            return Err("browser-restore-mapping");
        };
        if tail.len() != 32
            || !tail
                .bytes()
                .all(|v| v.is_ascii_hexdigit() && !v.is_ascii_uppercase())
            || old.contains(new.as_str())
            || !used.insert(new)
        {
            return Err("browser-restore-mapping");
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::portable::Profile;
    #[test]
    fn mappings_are_total_one_to_one_and_never_reuse_an_archived_identifier() {
        let p:Profile=serde_json::from_str(r#"{"version":1,"defaultId":"old-default","startup":"newTab","identities":[],"rules":[],"unavailableTargets":["old-default","idn-00000000000000000000000000000001"],"historyIncluded":false}"#).unwrap();
        let mut map: BTreeMap<String, String> = sources(&p)
            .into_iter()
            .enumerate()
            .map(|(i, id)| (id.into(), format!("idn-{:032x}", i + 10)))
            .collect();
        assert!(validate(&p, &map).is_ok());
        map.insert(
            "old-default".into(),
            "idn-0000000000000000000000000000000a".into(),
        );
        assert!(validate(&p, &map).is_err());
        map.insert(
            "old-default".into(),
            "idn-00000000000000000000000000000001".into(),
        );
        assert!(validate(&p, &map).is_err());
        map.remove("old-default");
        assert!(validate(&p, &map).is_err());
    }
}
