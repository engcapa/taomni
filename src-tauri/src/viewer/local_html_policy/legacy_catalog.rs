//! Pure, bounded interpretation of the legacy ordinary identity directory.
//! The caller supplies scalar readers only after validating a stable,
//! authorized source. No filesystem access, live SQLite connection, or
//! startup/restore hooks are owned by this module.
use super::{Evidence, IdentityRow, LegacyRow, LegacyRows, safe_id};
use serde::Deserialize;
use std::collections::HashSet;

pub(super) const MAX_CATALOG_BYTES: usize = 4 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Catalog {
    format_version: u32,
    revision: u64,
    default_id: String,
    identities: Vec<Member>,
    #[serde(default)]
    cleanup_pending: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Member {
    id: String,
    state: MemberState,
    is_default: bool,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum MemberState {
    Active,
    Disabled,
}

fn decode(bytes: &[u8]) -> Option<Catalog> {
    if bytes.len() > MAX_CATALOG_BYTES {
        return None;
    }
    let catalog: Catalog = serde_json::from_slice(bytes).ok()?;
    if catalog.format_version != 1
        || catalog.revision == 0
        || !safe_id(&catalog.default_id)
        || catalog.identities.is_empty()
    {
        return None;
    }
    // Case-equivalent partition names alias on Windows. Reject rather than
    // selecting one or reading the same physical identity twice.
    let mut ids = HashSet::new();
    for member in &catalog.identities {
        if !safe_id(&member.id) || !ids.insert(member.id.to_ascii_lowercase()) {
            return None;
        }
    }
    for id in &catalog.cleanup_pending {
        if !safe_id(id) || !ids.insert(id.to_ascii_lowercase()) {
            return None;
        }
    }
    let mut defaults = catalog.identities.iter().filter(|member| member.is_default);
    let default = defaults.next()?;
    if defaults.next().is_some()
        || default.id != catalog.default_id
        || default.state != MemberState::Active
    {
        return None;
    }
    Some(catalog)
}

pub(super) fn default_owner(bytes: &[u8]) -> Option<String> {
    decode(bytes).map(|catalog| catalog.default_id)
}

/// Read only the exact listed ordinary identities, including disabled rows.
/// Invalid or unreadable directory evidence never authorizes a fallback
/// source; only affirmative absence authorizes the pre-catalog app row.
pub(crate) fn collect_legacy_rows(
    catalog: Evidence<&[u8]>,
    read_app: impl FnOnce() -> Evidence<LegacyRow>,
    mut read_identity: impl FnMut(&str) -> Evidence<LegacyRow>,
) -> LegacyRows {
    let catalog = match catalog {
        Evidence::Missing => return LegacyRows::NoCatalog(read_app()),
        Evidence::Invalid => return LegacyRows::Invalid,
        Evidence::Unreadable => return LegacyRows::Unreadable,
        Evidence::Value(bytes) => match decode(bytes) {
            Some(value) => value,
            None => return LegacyRows::Invalid,
        },
    };
    let rows = catalog
        .identities
        .into_iter()
        .map(|member| {
            let row = read_identity(&member.id);
            IdentityRow { id: member.id, row }
        })
        .collect();
    LegacyRows::Ordinary {
        default_id: catalog.default_id,
        default_active: true,
        rows,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewer::local_html_policy::Link;
    use serde_json::{Value, json};

    fn catalog() -> Value {
        json!({
            "formatVersion": 1, "revision": 7, "defaultId": "ordinary-A",
            "identities": [
                {"id": "ordinary-A", "state": "active", "isDefault": true, "name": "not projected"},
                {"id": "ordinary-B", "state": "disabled", "isDefault": false}
            ],
            "cleanupPending": ["retired-C"],
            "rules": [{"selector": "never-projected.invalid"}],
            "lastRegularId": "ordinary-B"
        })
    }

    #[test]
    fn only_catalog_members_are_read_once_including_disabled_ordinary_identity() {
        let bytes = serde_json::to_vec(&catalog()).unwrap();
        let mut calls = Vec::new();
        let value = LegacyRow {
            revision: 2,
            scripts: Some(false),
            link: Some(Link::System),
        };
        let rows = collect_legacy_rows(
            Evidence::Value(bytes.as_slice()),
            || panic!("no app fallback"),
            |id| {
                calls.push(id.to_string());
                if id == "ordinary-B" {
                    Evidence::Value(value.clone())
                } else {
                    Evidence::Missing
                }
            },
        );
        assert_eq!(calls, ["ordinary-A", "ordinary-B"]);
        assert_eq!(
            rows,
            LegacyRows::Ordinary {
                default_id: "ordinary-A".into(),
                default_active: true,
                rows: vec![
                    IdentityRow {
                        id: "ordinary-A".into(),
                        row: Evidence::Missing
                    },
                    IdentityRow {
                        id: "ordinary-B".into(),
                        row: Evidence::Value(value)
                    },
                ]
            }
        );
    }

    #[test]
    fn only_affirmative_absence_allows_app_row() {
        let mut reads = 0;
        assert_eq!(
            collect_legacy_rows(
                Evidence::Missing,
                || {
                    reads += 1;
                    Evidence::Missing
                },
                |_| panic!("no catalog members")
            ),
            LegacyRows::NoCatalog(Evidence::Missing)
        );
        assert_eq!(reads, 1);
        for (input, expected) in [
            (Evidence::Invalid, LegacyRows::Invalid),
            (Evidence::Unreadable, LegacyRows::Unreadable),
        ] {
            assert_eq!(
                collect_legacy_rows(
                    input,
                    || panic!("no fallback"),
                    |_| panic!("no member reads")
                ),
                expected
            );
        }
    }

    #[test]
    fn invalid_directory_never_calls_a_scalar_reader() {
        let mut cases: Vec<Value> = Vec::new();
        for (field, value) in [
            ("formatVersion", json!(2)),
            ("revision", json!(0)),
            ("defaultId", json!("../outside")),
            ("identities", json!([])),
            ("cleanupPending", json!(["ordinary-b"])),
        ] {
            let mut c = catalog();
            c[field] = value;
            cases.push(c);
        }
        for (field, value) in [
            ("id", json!("ordinary-a")),
            ("state", json!("remote")),
            ("isDefault", json!(true)),
        ] {
            let mut c = catalog();
            c["identities"][1][field] = value;
            cases.push(c);
        }
        let mut disabled_default = catalog();
        disabled_default["identities"][0]["state"] = json!("disabled");
        cases.push(disabled_default);
        let mut wrong_default = catalog();
        wrong_default["identities"][0]["isDefault"] = json!(false);
        cases.push(wrong_default);
        let mut invalid: Vec<Vec<u8>> = cases
            .iter()
            .map(|c| serde_json::to_vec(c).unwrap())
            .collect();
        invalid.extend([
            b"not-json".to_vec(),
            vec![b' '; MAX_CATALOG_BYTES + 1],
            br#"{"formatVersion":1,"revision":7,"defaultId":"a","defaultId":"a","identities":[{"id":"a","state":"active","isDefault":true}]}"#.to_vec(),
            br#"{"formatVersion":1,"revision":7,"defaultId":"a","identities":[{"id":"a","id":"a","state":"active","isDefault":true}]}"#.to_vec(),
        ]);
        for bytes in invalid {
            assert_eq!(
                collect_legacy_rows(
                    Evidence::Value(bytes.as_slice()),
                    || panic!("no fallback"),
                    |_| panic!("no member reads")
                ),
                LegacyRows::Invalid
            );
        }
    }
}
