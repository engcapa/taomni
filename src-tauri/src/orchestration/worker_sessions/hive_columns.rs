//! Only the common, already approved Hive scalar shape. Product eligibility
//! and identification are checked by each coordinator before calling this.
use serde::{Deserialize, Serialize};
#[derive(Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Shape {
    pub data_type: String,
    pub nullable: bool,
}
pub(super) fn category(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "tinyint" | "smallint" | "integer" | "bigint" => "integer",
        "double" | "real" => "number",
        "boolean" => "boolean",
        "date" => "temporal",
        "varchar" => "text",
        _ => return None,
    })
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Field {
    pub name: String,
    pub position: usize,
    pub sql_type: String,
    pub nullable: bool,
}

#[cfg(target_os = "linux")]
use {
    super::{Failure, catalog::Target},
    Failure::{Failed, Permissions},
    uuid::Uuid,
};
#[cfg(target_os = "linux")]
type Result<T> = std::result::Result<T, Failure>;
#[cfg(target_os = "linux")]
pub(super) fn fields(
    t: &Target,
    shape: &[Shape],
    witness: Uuid,
    rows: Vec<Vec<String>>,
) -> Result<Vec<Field>> {
    if rows.len() != shape.len() || shape.len() != t.columns.len() {
        return Err(Permissions);
    }
    let expected = witness.to_string();
    rows.into_iter()
        .enumerate()
        .map(|(i, row)| {
            let [ordinal, name, kind, nullable, seen]: [String; 5] =
                row.try_into().map_err(|_| Failed)?;
            let position = i + 1;
            let nullable = match nullable.as_str() {
                "YES" => true,
                "NO" => false,
                _ => return Err(Failed),
            };
            if ordinal != position.to_string()
                || seen != expected
                || name != t.columns[i]
                || kind != shape[i].data_type
                || nullable != shape[i].nullable
            {
                return Err(Permissions);
            }
            Ok(Field {
                position,
                name,
                sql_type: kind,
                nullable,
            })
        })
        .collect()
}
