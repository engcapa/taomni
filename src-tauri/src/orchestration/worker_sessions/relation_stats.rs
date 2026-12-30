//! Authorize two coarse planner estimates for one enrolled ordinary heap.
//! No object number, exact catalog value or business column is deliverable.
use super::{
    Engine, Failure, OrchestrationService, Review, Scope,
    catalog::{Target, identifier},
    denied,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Pin {
    pub database_oid: u32,
    pub namespace_oid: u32,
    pub relation_oid: u32,
    pub file_node: u32,
}

impl Pin {
    fn valid(&self) -> bool {
        // OIDs in different catalogs may coincide. A freshly created heap
        // also typically has equal relation OID and physical file number.
        self.database_oid >= 16384
            && (self.namespace_oid >= 16384 || self.namespace_oid == 2200)
            && self.relation_oid >= 16384
            && self.file_node >= 16384
    }

    pub(super) fn matches(&self, target: &Target) -> bool {
        self.valid()
            && target.engine == Engine::Postgresql
            // 17 introduced MAINTAIN. The present authority probe is not
            // sufficient to exclude it on a newer server.
            && (14..=16).contains(&target.server_major)
            && target.foreign_key.is_none()
            && target.columns.is_empty()
            && target.indexes.is_empty()
            && target.mysql_indexes.is_empty()
            && identifier(&target.database)
            && !matches!(target.database.as_str(), "postgres" | "template0" | "template1")
            && identifier(&target.table)
            && identifier(&target.schema)
            && !target.schema.starts_with("pg_")
            && target.schema != "information_schema"
            && (self.namespace_oid != 2200 || target.schema == "public")
    }
}

pub(super) fn requested<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Pin>, D::Error> {
    let pin = Pin::deserialize(d)?;
    if !pin.valid() {
        return Err(serde::de::Error::custom(
            "invalid planner estimate selection",
        ));
    }
    Ok(Some(pin))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Consent {
    confirmed: bool,
    accept_approximation: bool,
    no_business_access: bool,
    target_ref: String,
    stats_owner: String,
    database: String,
    schema: String,
    table: String,
    relation_stats: Pin,
}

pub(super) fn consent<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Consent>, D::Error> {
    Consent::deserialize(d).map(Some)
}

pub(super) fn confirm(
    owner: &OrchestrationService,
    review: &Review,
    choice: Option<&Consent>,
) -> super::Result<Option<String>> {
    if review.access.scope != Scope::PostgresStats {
        return if choice.is_none() {
            Ok(None)
        } else {
            Err(denied())
        };
    }
    let decision = choice.ok_or_else(denied)?;
    let remote = review.remote().map_err(|_| denied())?;
    let target = &remote.source.target;
    let reference = target.digest();
    if !decision.confirmed
        || !decision.accept_approximation
        || !decision.no_business_access
        || decision.target_ref != reference
        || decision.database != target.database
        || decision.schema != target.schema
        || decision.table != target.table
        || approved(target).map_err(|_| denied())? != &decision.relation_stats
    {
        return Err(denied());
    }
    remote.selection_grant.as_ref().ok_or_else(denied)?.accept(
        owner,
        Scope::PostgresStats,
        &decision.stats_owner,
    )?;
    Ok(Some(reference))
}

pub(super) fn approved(target: &Target) -> Result<&Pin, Failure> {
    target
        .relation_stats
        .as_ref()
        .filter(|pin| pin.matches(target))
        .ok_or(Failure::Permissions)
}

// All intermediate values remain local to this inspection. PostgreSQL stores
// reltuples as float4, so a cast to float8 cannot lose catalog precision.
pub(super) struct Record {
    pub database_oid: i64,
    pub namespace_oid: i64,
    pub relation_oid: i64,
    pub file_node: i64,
    pub tuples: f64,
    pub pages: i32,
    pub block_bytes: i32,
}

const ROW_LIMIT: u64 = 1_000_000_000_000;
const MIB: u64 = 1024 * 1024;
const HEAP_LIMIT: u64 = MIB * MIB;

#[derive(Serialize)]
struct Band {
    from: u64,
    below: u64,
}

impl Band {
    fn new(value: u64, width: u64) -> Self {
        let from = value / width * width;
        Self {
            from,
            below: from + width,
        }
    }
}

struct Bands {
    rows: Band,
    heap_mib: Band,
}

impl Record {
    fn estimates(&self) -> Result<Option<Bands>, Failure> {
        if !matches!(self.block_bytes, 1024 | 2048 | 4096 | 8192 | 16384 | 32768)
            || self.pages < 0
            || !self.tuples.is_finite()
        {
            return Err(Failure::Permissions);
        }
        let bytes = u64::from(self.pages as u32) * u64::from(self.block_bytes as u32);
        if bytes >= HEAP_LIMIT {
            return Err(Failure::Permissions);
        }
        // -1 is the documented absence of a row estimate. In this case
        // relpages can be zero even for a populated table. Withhold both.
        if self.tuples == -1.0 {
            return Ok(None);
        }
        if self.tuples.is_sign_negative()
            || self.tuples >= ROW_LIMIT as f64
            || (self.pages == 0 && self.tuples > 0.0)
        {
            return Err(Failure::Permissions);
        }
        Ok(Some(Bands {
            rows: Band::new(self.tuples.floor() as u64, 1000),
            heap_mib: Band::new(bytes / MIB, 1),
        }))
    }
}

pub(super) struct Observation {
    reference: String,
    ticket: zeroize::Zeroizing<String>,
    bands: Option<Bands>,
}

impl Observation {
    pub(super) fn checked(ticket: &str, target: &Target, record: Record) -> Result<Self, Failure> {
        let pin = approved(target)?;
        if ticket.is_empty()
            || record.database_oid != i64::from(pin.database_oid)
            || record.namespace_oid != i64::from(pin.namespace_oid)
            || record.relation_oid != i64::from(pin.relation_oid)
            || record.file_node != i64::from(pin.file_node)
        {
            return Err(Failure::Permissions);
        }
        Ok(Self {
            reference: target.digest(),
            ticket: zeroize::Zeroizing::new(ticket.to_owned()),
            bands: record.estimates()?,
        })
    }

    pub(super) fn belongs_to(&self, review: &Review) -> bool {
        review.access.scope == Scope::PostgresStats
            && review.token == self.ticket.as_str()
            && review
                .remote()
                .is_ok_and(|r| r.source.target.digest() == self.reference)
    }

    pub(super) fn response(&self, target: &Target, operation: &str) -> super::Result<Value> {
        approved(target).map_err(|_| denied())?;
        if target.digest() != self.reference || target.scope() != Scope::PostgresStats {
            return Err(denied());
        }
        let bands = self.bands.as_ref();
        Ok(json!({
            "operationId":operation,"action":super::PG_STATS,
            "schema":target.schema,"table":target.table,"source":"pgClassPlanner",
            "estimatedRows":bands.map(|b| &b.rows),
            "estimatedHeapMiB":bands.map(|b| &b.heap_mib)
        }))
    }
}

pub(super) fn bound(review: &Review, projection: &super::Projection) -> bool {
    match projection {
        super::Projection::RelationStats(value) => value.belongs_to(review),
        _ => review.access.scope != Scope::PostgresStats,
    }
}
