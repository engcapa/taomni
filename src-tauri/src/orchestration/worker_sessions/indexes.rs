//! Explicit index names are a different disclosure from column metadata.
//! No DDL, predicates, expressions, rows, statistics or owners cross this boundary.
use super::{
    Failure, Scope,
    catalog::{Target, identifier},
    denied,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use zeroize::Zeroize;

const INDEX_LIMIT: usize = 16;
const KEY_LIMIT: usize = 16;

fn names(values: &[String], limit: usize) -> bool {
    (1..=limit).contains(&values.len())
        && values.iter().all(|v| identifier(v))
        && values.iter().collect::<BTreeSet<_>>().len() == values.len()
}

pub(super) fn requested<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    let values = Vec::<String>::deserialize(d)?;
    if !names(&values, INDEX_LIMIT) {
        return Err(serde::de::Error::custom("invalid index selection"));
    }
    Ok(values)
}

// MySQL may hide individual key parts when the role has only column
// grants. Require a separately reviewed width as well as a contiguous
// ordinal sequence. Never infer a complete index from a visible prefix.
#[derive(Deserialize, Serialize, PartialEq, Eq, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct MysqlIndex {
    pub name: String,
    pub key_parts: u8,
}

fn mysql_names(values: &[MysqlIndex]) -> bool {
    (1..=INDEX_LIMIT).contains(&values.len())
        && values.iter().all(|row| {
            (row.name == "PRIMARY" || (identifier(&row.name) && row.name != "primary"))
                && (1..=KEY_LIMIT).contains(&usize::from(row.key_parts))
        })
        && values
            .iter()
            .map(|row| &row.name)
            .collect::<BTreeSet<_>>()
            .len()
            == values.len()
}

pub(super) fn mysql_requested<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Vec<MysqlIndex>, D::Error> {
    let values = Vec::<MysqlIndex>::deserialize(d)?;
    if !mysql_names(&values) {
        return Err(serde::de::Error::custom("invalid MySQL index selection"));
    }
    Ok(values)
}

pub(super) fn mysql_supported(target: &Target) -> bool {
    let Some(pin) = &target.mysql else {
        return false;
    };
    let release = pin
        .server_version
        .split(['-', '+', '_'])
        .next()
        .unwrap_or_default();
    let Some(patch) = release.get(4..).and_then(|v| v.parse::<u16>().ok()) else {
        return false;
    };
    (release.starts_with("8.4.") || release.starts_with("8.0.") && patch >= 13)
        && mysql_names(&target.mysql_indexes)
        && target
            .mysql_indexes
            .iter()
            .all(|row| usize::from(row.key_parts) <= target.columns.len())
}

#[derive(Serialize)]
pub(super) struct Index {
    name: String,
    columns: Vec<String>,
    unique: bool,
    primary: bool,
    method: &'static str,
}

impl Drop for Index {
    fn drop(&mut self) {
        self.name.zeroize();
        self.columns.zeroize();
    }
}

impl Index {
    pub(super) fn btree(
        target: &Target,
        ordinal: usize,
        name: String,
        count: i16,
        columns: Vec<String>,
        unique: bool,
        primary: bool,
    ) -> Result<Self, Failure> {
        let row = Self {
            name,
            columns,
            primary,
            unique,
            method: "btree",
        };
        if usize::try_from(count) != Ok(row.columns.len()) || !row.allowed(target, ordinal) {
            return Err(Failure::Permissions);
        }
        Ok(row)
    }

    fn allowed(&self, target: &Target, ordinal: usize) -> bool {
        let named = match target.scope() {
            Scope::PostgresIndexes => {
                target.indexes.get(ordinal) == Some(&self.name) && identifier(&self.name)
            }
            Scope::MysqlIndexes => target.mysql_indexes.get(ordinal).is_some_and(|row| {
                self.name == row.name
                    && self.primary == (row.name == "PRIMARY")
                    && self.columns.len() == usize::from(row.key_parts)
            }),
            _ => false,
        };
        named
            && self.method == "btree"
            && (!self.primary || self.unique)
            && names(&self.columns, KEY_LIMIT)
            && self.columns.iter().all(|key| target.columns.contains(key))
    }
}

pub(super) fn response(rows: &[Index], target: &Target, operation: &str) -> super::Result<Value> {
    let expected = match target.scope() {
        Scope::PostgresIndexes
            if target.mysql_indexes.is_empty() && names(&target.indexes, INDEX_LIMIT) =>
        {
            target.indexes.len()
        }
        Scope::MysqlIndexes if target.indexes.is_empty() && mysql_supported(target) => {
            target.mysql_indexes.len()
        }
        _ => return Err(denied()),
    };
    if rows.len() != expected
        || rows.iter().filter(|v| v.primary).count() > 1
        || rows
            .iter()
            .enumerate()
            .any(|(i, row)| !row.allowed(target, i))
    {
        return Err(denied());
    }
    Ok(
        json!({"operationId":operation,"action":target.scope().action(),
        "schema":target.schema,"table":target.table,"indexes":rows}),
    )
}
