//! The owner authorizes one directed relationship between two exact ordinary
//! PostgreSQL tables. No wildcard, expression, rule body or data row.
use super::{
    Engine, Failure, OrchestrationService, Review, Scope,
    catalog::{Target, identifier},
    denied,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Pin {
    pub name: String,
    pub table: String,
    pub columns: Vec<String>,
    pub source_oid: u32,
    pub target_oid: u32,
    pub constraint_oid: u32,
}

fn names(items: &[String]) -> bool {
    (1..=16).contains(&items.len())
        && items.iter().all(|s| identifier(s))
        && items.iter().collect::<BTreeSet<_>>().len() == items.len()
}

impl Pin {
    fn valid(&self) -> bool {
        let objects = [self.source_oid, self.target_oid, self.constraint_oid];
        identifier(&self.name)
            && identifier(&self.table)
            && names(&self.columns)
            && objects.iter().all(|oid| *oid >= 16384)
            && objects.into_iter().collect::<BTreeSet<_>>().len() == 3
    }
    pub(super) fn matches(&self, target: &Target) -> bool {
        // 17 introduced additional maintenance permissions. 18 also
        // distinguishes temporal and unenforced keys. Do not infer either.
        self.valid()
            && target.engine == Engine::Postgresql
            && (14..=16).contains(&target.server_major)
            && target.indexes.is_empty()
            && target.mysql_indexes.is_empty()
            && identifier(&target.table)
            && identifier(&target.schema)
            && !target.schema.starts_with("pg_")
            && target.schema != "information_schema"
            && self.table != target.table
            && self.columns.len() == target.columns.len()
            && names(&target.columns)
    }
}

pub(super) fn requested<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Pin>, D::Error> {
    let pin = Pin::deserialize(d)?;
    if !pin.valid() {
        return Err(serde::de::Error::custom("invalid foreign key selection"));
    }
    Ok(Some(pin))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Consent {
    confirmed: bool,
    both_tables: bool,
    target_ref: String,
    foreign_key_owner: String,
    schema: String,
    table: String,
    columns: Vec<String>,
    foreign_key: Pin,
}

pub(super) fn consent<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Consent>, D::Error> {
    Consent::deserialize(d).map(Some)
}

pub(super) fn confirm(
    owner: &OrchestrationService,
    review: &Review,
    choice: Option<&Consent>,
) -> super::Result<Option<String>> {
    if review.access.scope != Scope::PostgresForeignKey {
        return if choice.is_none() {
            Ok(None)
        } else {
            Err(denied())
        };
    }
    let confirmed = choice.ok_or_else(denied)?;
    let remote = review.remote().map_err(|_| denied())?;
    let target = &remote.source.target;
    let reference = target.digest();
    if !confirmed.confirmed
        || !confirmed.both_tables
        || confirmed.target_ref != reference
        || confirmed.schema != target.schema
        || confirmed.table != target.table
        || confirmed.columns != target.columns
        || target.foreign_key.as_ref() != Some(&confirmed.foreign_key)
        || !confirmed.foreign_key.matches(target)
    {
        return Err(denied());
    }
    let grant = remote.selection_grant.as_ref().ok_or_else(denied)?;
    grant.accept(
        owner,
        Scope::PostgresForeignKey,
        &confirmed.foreign_key_owner,
    )?;
    Ok(Some(reference))
}

pub(super) fn approved(target: &Target) -> Result<&Pin, Failure> {
    target
        .foreign_key
        .as_ref()
        .filter(|pin| pin.matches(target))
        .ok_or(Failure::Permissions)
}

// A wire record exists only while validating the result inside the original
// read-only snapshot. Persist neither OIDs nor mapping names in history.
pub(super) struct Record {
    pub source_oid: i64,
    pub target_oid: i64,
    pub constraint_oid: i64,
    pub name: String,
    pub columns: Vec<String>,
    pub target_columns: Vec<String>,
    pub method: String,
    pub on_update: String,
    pub on_delete: String,
    pub deferrable: bool,
    pub initially_deferred: bool,
}

fn rule(code: &str) -> Result<&'static str, Failure> {
    match code {
        "a" => Ok("noAction"),
        "r" => Ok("restrict"),
        "c" => Ok("cascade"),
        _ => Err(Failure::Permissions),
    }
}

pub(super) struct Observation {
    reference: String,
    ticket: zeroize::Zeroizing<String>,
    method: &'static str,
    on_update: &'static str,
    on_delete: &'static str,
    deferrable: bool,
    initially_deferred: bool,
}

impl Observation {
    pub(super) fn checked(ticket: &str, target: &Target, record: Record) -> Result<Self, Failure> {
        let pin = approved(target)?;
        if ticket.is_empty()
            || record.source_oid != i64::from(pin.source_oid)
            || record.target_oid != i64::from(pin.target_oid)
            || record.constraint_oid != i64::from(pin.constraint_oid)
            || record.name != pin.name
            || record.columns != target.columns
            || record.target_columns != pin.columns
            || record.initially_deferred && !record.deferrable
        {
            return Err(Failure::Permissions);
        }
        let method = match record.method.as_str() {
            "s" => "simple",
            "f" => "full",
            _ => return Err(Failure::Permissions),
        };
        Ok(Self {
            reference: target.digest(),
            ticket: zeroize::Zeroizing::new(ticket.to_owned()),
            method,
            on_update: rule(&record.on_update)?,
            on_delete: rule(&record.on_delete)?,
            deferrable: record.deferrable,
            initially_deferred: record.initially_deferred,
        })
    }
    pub(super) fn belongs_to(&self, review: &Review) -> bool {
        review.access.scope == Scope::PostgresForeignKey
            && review.token == self.ticket.as_str()
            && review
                .remote()
                .is_ok_and(|r| r.source.target.digest() == self.reference)
    }
    pub(super) fn response(&self, target: &Target, operation: &str) -> super::Result<Value> {
        let pin = approved(target).map_err(|_| denied())?;
        if target.digest() != self.reference || target.scope() != Scope::PostgresForeignKey {
            return Err(denied());
        }
        let pairs = target
            .columns
            .iter()
            .zip(&pin.columns)
            .map(|(column, referenced)| json!({"column":column,"referencedColumn":referenced}))
            .collect::<Vec<_>>();
        Ok(
            json!({"operationId":operation,"action":super::PG_FOREIGN_KEY,
            "schema":target.schema,"table":target.table,"constraint":pin.name,"references":pin.table,
            "pairs":pairs,"match":self.method,"onUpdate":self.on_update,"onDelete":self.on_delete,
            "deferrable":self.deferrable,"initiallyDeferred":self.initially_deferred}),
        )
    }
}
