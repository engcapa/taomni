//! The saved PanWeiDB wire label is insufficient for authorization. Bind
//! the release probe, server identity and enrolled physical column numbers
//! separately from the existing PostgreSQL and GUI connections.
use super::{
    Engine, Failure, OrchestrationService, Projection, Review, Scope,
    catalog::{Target, identifier},
    denied,
    metadata::Column,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(target_os = "linux")]
mod catalog;
#[cfg(target_os = "linux")]
mod tls;
#[cfg(target_os = "linux")]
mod transport;
#[cfg(all(test, target_os = "linux"))]
pub(super) use transport::cancel_probe;
#[cfg(target_os = "linux")]
pub(super) use transport::read;

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Eq)]
enum Function {
    #[serde(rename = "pw_version")]
    Product,
    #[serde(rename = "version")]
    Kernel,
}

#[derive(Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Pin {
    release: String,
    version_function: Function,
    version_sha256: String,
    root_sha256: String,
    certificate_sha256: String,
    role_oid: u32,
    database_oid: u32,
    namespace_oid: u32,
    relation_oid: u32,
    file_node: u32,
    attribute_numbers: Vec<i16>,
}
impl Pin {
    fn valid(&self) -> bool {
        let hashes = [
            &self.version_sha256,
            &self.root_sha256,
            &self.certificate_sha256,
        ];
        matches!(self.release.as_str(), "V3.0-S3.5.0" | "V3.0-S3.5.0_B02")
            && hashes.iter().copied().collect::<BTreeSet<_>>().len() == 3
            && hashes.iter().all(|v| {
                v.len() == 64
                    && v.bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                    && v.bytes().any(|b| b != b'0')
            })
            && [
                self.role_oid,
                self.database_oid,
                self.namespace_oid,
                self.relation_oid,
                self.file_node,
            ]
            .iter()
            .all(|&v| v >= 16384)
            && (1..=32).contains(&self.attribute_numbers.len())
            && self
                .attribute_numbers
                .iter()
                .all(|v| (1..=1600).contains(v))
            && self.attribute_numbers.iter().collect::<BTreeSet<_>>().len()
                == self.attribute_numbers.len()
    }
}

pub(super) fn requested<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Pin>, D::Error> {
    let pin = Pin::deserialize(d)?;
    if !pin.valid() {
        return Err(serde::de::Error::custom("invalid PanWeiDB registration"));
    }
    Ok(Some(pin))
}

pub(super) fn same_instance(one: &Target, other: &Target) -> bool {
    one.panwei
        .as_ref()
        .zip(other.panwei.as_ref())
        .is_some_and(|(a, b)| a.certificate_sha256 == b.certificate_sha256)
}

pub(super) fn approved(t: &Target) -> Result<&Pin, Failure> {
    let pin = t
        .panwei
        .as_ref()
        .filter(|v| v.valid())
        .ok_or(Failure::Permissions)?;
    if t.engine != Engine::Panweidb
        || t.server_major != 3
        || t.mysql.is_some()
        || t.mariadb.is_some()
        || t.foreign_key.is_some()
        || t.relation_stats.is_some()
        || !t.indexes.is_empty()
        || !t.mysql_indexes.is_empty()
        || t.redis.is_some()
        || t.hbase.is_some()
        || t.ssh.is_some()
        || t.object.is_some()
        || !super::catalog::host(&t.host)
        || !t.host.contains('.')
        || t.host != t.host.to_ascii_lowercase()
        || !t
            .host
            .rsplit('.')
            .next()
            .is_some_and(|s| s.bytes().any(|c| c.is_ascii_lowercase()))
        || t.host.contains(':')
        || [&t.principal, &t.database, &t.schema, &t.table]
            .into_iter()
            .any(|v| !identifier(v) || v.starts_with("pg_") || v.starts_with("gs_"))
        || !t.principal.starts_with("pw_")
        || t.principal.len() < 4
        || t.principal.len() > 32
        || matches!(
            t.schema.as_str(),
            "public"
                | "information_schema"
                | "dbe_perf"
                | "db4ai"
                | "dbe_pldeveloper"
                | "snapshot"
                | "sys"
                | "pkg_service"
        )
        || matches!(
            t.database.as_str(),
            "postgres" | "template0" | "template1" | "gaussdb"
        )
        || t.columns.len() != pin.attribute_numbers.len()
        || !t.columns.iter().all(|v| identifier(v))
        || t.columns.iter().collect::<BTreeSet<_>>().len() != t.columns.len()
    {
        return Err(Failure::Permissions);
    }
    Ok(pin)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Consent {
    confirmed: bool,
    metadata_only: bool,
    panwei_owner: String,
    target_ref: String,
    database: String,
    schema: String,
    table: String,
    columns: Vec<String>,
    panwei: Pin,
}

pub(super) fn consent<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Consent>, D::Error> {
    Consent::deserialize(d).map(Some)
}

pub(super) fn confirm(
    owner: &OrchestrationService,
    review: &Review,
    choice: Option<&Consent>,
) -> super::Result<Option<String>> {
    if review.access.scope != Scope::PanweiColumns {
        return if choice.is_none() {
            Ok(None)
        } else {
            Err(denied())
        };
    }
    let choice = choice.ok_or_else(denied)?;
    let remote = review.remote().map_err(|_| denied())?;
    let t = &remote.source.target;
    let reference = t.digest();
    if !choice.confirmed
        || !choice.metadata_only
        || choice.target_ref != reference
        || choice.database != t.database
        || choice.schema != t.schema
        || choice.table != t.table
        || choice.columns != t.columns
        || &choice.panwei != approved(t).map_err(|_| denied())?
    {
        return Err(denied());
    }
    remote.selection_grant.as_ref().ok_or_else(denied)?.accept(
        owner,
        Scope::PanweiColumns,
        &choice.panwei_owner,
    )?;
    Ok(Some(reference))
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Field {
    pub name: String,
    pub number: i16,
    pub type_oid: i64,
    pub nullable: bool,
}

fn category(oid: i64) -> Result<&'static str, Failure> {
    match oid {
        16 => Ok("boolean"),
        20 | 21 | 23 => Ok("integer"),
        700 | 701 | 1700 => Ok("number"),
        25 | 1042 | 1043 => Ok("text"),
        1082 | 1083 | 1114 | 1184 | 1186 | 1266 => Ok("temporal"),
        17 => Ok("binary"),
        2950 => Ok("uuid"),
        _ => Err(Failure::Failed),
    }
}

pub(super) struct Observation {
    reference: String,
    ticket: zeroize::Zeroizing<String>,
    columns: Vec<Column>,
}
impl Observation {
    pub(super) fn checked(ticket: &str, t: &Target, rows: Vec<Field>) -> Result<Self, Failure> {
        let pin = approved(t)?;
        if ticket.is_empty() || rows.len() != t.columns.len() {
            return Err(Failure::Permissions);
        }
        // Query order is physical. Only the original ordered disclosure is delivered.
        let mut by_number = rows
            .into_iter()
            .map(|r| (r.number, r))
            .collect::<BTreeMap<_, _>>();
        let columns = t
            .columns
            .iter()
            .zip(&pin.attribute_numbers)
            .map(|(expected, num)| {
                let field = by_number.remove(num).ok_or(Failure::Permissions)?;
                Column::checked(
                    expected,
                    field.name,
                    category(field.type_oid)?,
                    field.nullable,
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            reference: t.digest(),
            ticket: zeroize::Zeroizing::new(ticket.to_owned()),
            columns,
        })
    }

    pub(super) fn response(&self, t: &Target, operation: &str) -> super::Result<Value> {
        approved(t).map_err(|_| denied())?;
        if self.reference != t.digest() {
            return Err(denied());
        }
        Ok(
            json!({"operationId":operation,"action":super::PANWEI,"schema":t.schema,"table":t.table,"columns":self.columns}),
        )
    }
}

pub(super) fn bound(review: &Review, projection: &Projection) -> bool {
    match projection {
        Projection::PanweiColumns(value) => {
            review.access.scope == Scope::PanweiColumns
                && value.ticket.as_str() == review.token
                && review
                    .remote()
                    .is_ok_and(|r| r.source.target.digest() == value.reference)
        }
        _ => review.access.scope != Scope::PanweiColumns,
    }
}

#[cfg(all(test, target_os = "linux"))]
pub(super) fn example() -> Value {
    json!({"id":"panwei_geometry","sessionId":"feab64e5-9bdb-43ec-b9dd-c92a5154e97f","credentialId":"9cb3e4a7-a9f4-4400-88c8-0adb1ec84786","engine":"panweidb",
    "environment":"test","classification":"internal","host":"catalog.invalid","port":5432,"database":"geometry","principal":"pw_reader","serverMajor":3,"schema":"approved","table":"shapes",
    "columns":["shape_id","name"],"panwei":{
        "release":"V3.0-S3.5.0_B02","versionFunction":"pw_version","versionSha256":"a".repeat(64),
        "rootSha256":"b".repeat(64),"certificateSha256":"c".repeat(64),
        "roleOid":17000,"databaseOid":17001,"namespaceOid":17002,"relationOid":17003,"fileNode":17004,"attributeNumbers":[2,1]
    }})
}
