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
        target.indexes.get(ordinal) == Some(&self.name)
            && identifier(&self.name)
            && self.method == "btree"
            && (!self.primary || self.unique)
            && names(&self.columns, KEY_LIMIT)
            && self.columns.iter().all(|key| target.columns.contains(key))
    }
}

pub(super) fn response(rows: &[Index], target: &Target, operation: &str) -> super::Result<Value> {
    if target.scope() != Scope::PostgresIndexes
        || !names(&target.indexes, INDEX_LIMIT)
        || rows.len() != target.indexes.len()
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
