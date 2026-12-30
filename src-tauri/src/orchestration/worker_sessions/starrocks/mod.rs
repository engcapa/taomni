//! A signed-off StarRocks 4.1.0 FE endpoint, distinct from the MySQL
//! protocol connection. The existing profile provides only the identity
//! and Vault reference. An HTTPS request needs its own explicit consent.
use super::{
    Engine, Failure, OrchestrationService, Projection, Review, Scope,
    catalog::{Target, identifier},
    denied,
    metadata::Column,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[cfg(target_os = "linux")]
mod catalog;
#[cfg(target_os = "linux")]
mod transport;
#[cfg(all(test, target_os = "linux"))]
pub(super) use transport::cancel_probe;
#[cfg(target_os = "linux")]
pub(super) use transport::read;

fn digest(s: &str, n: usize) -> bool {
    s.len() == n
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        && s.bytes().any(|b| b != b'0')
}

fn version(s: &str) -> bool {
    s.strip_prefix("4.1.0 ")
        .is_some_and(|build| (7..=40).contains(&build.len()) && digest(build, build.len()))
}

#[derive(Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Shape {
    data_type: String,
    nullable: bool,
}
fn category(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "tinyint" | "smallint" | "int" | "bigint" => "integer",
        "double" | "float" => "number",
        "boolean" => "boolean",
        "date" | "datetime" => "temporal",
        "char" | "varchar" => "text",
        _ => return None,
    })
}

#[derive(Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Pin {
    release: String,
    session_port: u16,
    root_sha256: String,
    certificate_sha256: String,
    reader_host: String,
    table_id: String,
    columns: Vec<Shape>,
}
impl Pin {
    fn valid(&self) -> bool {
        version(&self.release)
            && self.session_port == 9030
            && self
                .reader_host
                .parse::<std::net::Ipv4Addr>()
                .is_ok_and(|ip| {
                    ip.to_string() == self.reader_host
                        && !ip.is_unspecified()
                        && !ip.is_broadcast()
                        && !ip.is_multicast()
                        && !ip.is_link_local()
                        && (1..224).contains(&ip.octets()[0])
                })
            && self
                .table_id
                .parse::<i64>()
                .is_ok_and(|i| i > 0 && i.to_string() == self.table_id)
            && digest(&self.root_sha256, 64)
            && digest(&self.certificate_sha256, 64)
            && self.root_sha256 != self.certificate_sha256
            && (1..=32).contains(&self.columns.len())
            && self
                .columns
                .iter()
                .all(|s| category(&s.data_type).is_some())
    }
    pub(super) fn session_port(&self) -> u16 {
        self.session_port
    }
    pub(super) fn session(&self, t: &Target, options: &Value) -> bool {
        let network = &options["networkSettings"];
        self.valid()
            && t.engine == Engine::Starrocks
            && options["dbSsl"] == true
            && [
                "dbChProtocol",
                "dbCatalog",
                "dbPrestoDialect",
                "dbHttpPort",
                "dbRedisIndex",
            ]
            .iter()
            .all(|k| options.get(*k).is_none())
            && options["dbDatabase"] == t.database
            && [
                "proxyCommand",
                "jumpSessionId",
                "privateKey",
                "privateKeyRef",
                "passphraseRef",
                "keyPassphrase",
            ]
            .iter()
            .all(|key| options.get(key).is_none_or(|v| v.is_null() || v == ""))
            && ["remoteForwards", "dynamicForwards"].iter().all(|key| {
                network
                    .get(key)
                    .is_none_or(|v| v.as_array().is_some_and(Vec::is_empty))
            })
    }
}
pub(super) fn requested<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Pin>, D::Error> {
    let pin = Pin::deserialize(d)?;
    if !pin.valid() {
        return Err(serde::de::Error::custom("invalid StarRocks registration"));
    }
    Ok(Some(pin))
}

// A second catalog entry cannot alias either port or a pinned FE leaf.
// A StarRocks cluster behind a rotating or shared certificate is unsupported.
pub(super) fn overlaps(one: &Target, other: &Target) -> bool {
    one.starrocks.as_ref().is_some_and(|pin| {
        other
            .starrocks
            .as_ref()
            .is_some_and(|p| p.certificate_sha256 == pin.certificate_sha256)
            || (one.host.eq_ignore_ascii_case(&other.host)
                && (other.port == pin.session_port
                    || other.port == one.port
                    || one.principal.eq_ignore_ascii_case(&other.principal)
                    || other.starrocks.is_some()))
    })
}
pub(super) fn approved(t: &Target) -> Result<&Pin, Failure> {
    let pin = t
        .starrocks
        .as_ref()
        .filter(|p| p.valid())
        .ok_or(Failure::Permissions)?;
    if t.engine != Engine::Starrocks
        || t.server_major != 4
        || t.schema != t.database
        || t.mysql.is_some()
        || t.mariadb.is_some()
        || t.panwei.is_some()
        || t.clickhouse.is_some()
        || t.foreign_key.is_some()
        || t.relation_stats.is_some()
        || !t.indexes.is_empty()
        || !t.mysql_indexes.is_empty()
        || t.redis.is_some()
        || t.hbase.is_some()
        || t.ssh.is_some()
        || t.object.is_some()
        || t.port != 8443
        || !super::catalog::host(&t.host)
        || !t.host.contains('.')
        || t.host.contains(':')
        || !t
            .host
            .rsplit('.')
            .next()
            .is_some_and(|last| last.bytes().any(|b| b.is_ascii_lowercase()))
        || ![&t.principal, &t.database, &t.table]
            .iter()
            .all(|v| identifier(v) && !v.starts_with("pg_"))
        || !t.principal.starts_with("sr_")
        || !(4..=32).contains(&t.principal.len())
        || matches!(
            t.database.as_str(),
            "default" | "system" | "information_schema" | "mysql" | "sys" | "default_catalog"
        )
        || t.columns.len() != pin.columns.len()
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
    use_https_with_vault: bool,
    starrocks_owner: String,
    target_ref: String,
    database: String,
    schema: String,
    table: String,
    columns: Vec<String>,
    starrocks: Pin,
}

pub(super) fn consent<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Consent>, D::Error> {
    Consent::deserialize(d).map(Some)
}

pub(super) fn confirm(
    owner: &OrchestrationService,
    review: &Review,
    choice: Option<&Consent>,
) -> super::Result<Option<String>> {
    if review.access.scope != Scope::StarrocksColumns {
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
        || !choice.use_https_with_vault
        || choice.target_ref != reference
        || choice.database != t.database
        || choice.schema != t.schema
        || choice.table != t.table
        || choice.columns != t.columns
        || &choice.starrocks != approved(t).map_err(|_| denied())?
    {
        return Err(denied());
    }
    remote.selection_grant.as_ref().ok_or_else(denied)?.accept(
        owner,
        Scope::StarrocksColumns,
        &choice.starrocks_owner,
    )?;
    Ok(Some(reference))
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Field {
    pub name: String,
    pub position: usize,
    pub sql_type: String,
    pub nullable: bool,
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
        let columns = rows
            .into_iter()
            .enumerate()
            .map(|(i, row)| {
                if row.position != i + 1
                    || row.sql_type != pin.columns[i].data_type
                    || row.nullable != pin.columns[i].nullable
                {
                    return Err(Failure::Permissions);
                }
                let category = category(&row.sql_type).ok_or(Failure::Failed)?;
                Column::checked(&t.columns[i], row.name, category, row.nullable)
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
            json!({"operationId":operation,"action":super::STARROCKS,"schema":t.schema,"table":t.table,"columns":self.columns}),
        )
    }
}

pub(super) fn bound(review: &Review, projection: &Projection) -> bool {
    match projection {
        Projection::StarrocksColumns(value) => {
            review.access.scope == Scope::StarrocksColumns
                && value.ticket.as_str() == review.token
                && review
                    .remote()
                    .is_ok_and(|r| r.source.target.digest() == value.reference)
        }
        _ => review.access.scope != Scope::StarrocksColumns,
    }
}

#[cfg(all(test, target_os = "linux"))]
pub(super) fn example() -> Value {
    json!({"id":"sr_geometry","sessionId":"feab64e5-9bdb-43ec-b9dd-c92a5154e97f","credentialId":"9cb3e4a7-a9f4-4400-88c8-0adb1ec84786","engine":"starrocks",
    "environment":"test","classification":"internal","host":"catalog.invalid","port":8443,"database":"geometry","principal":"sr_reader","serverMajor":4,"schema":"geometry","table":"shapes",
    "columns":["shape_id","name"],"starrocks":{
        "release":"4.1.0 0782ad7","sessionPort":9030,"rootSha256":"b".repeat(64),"certificateSha256":"c".repeat(64),
        "readerHost":"192.0.2.84","tableId":"50342",
        "columns":[{"dataType":"bigint","nullable":false},{"dataType":"varchar","nullable":true}]
    }})
}
