//! PrestoDB 0.300 on a dedicated HTTPS coordinator. A saved Presto profile is
//! eligible only with the explicit PrestoDB dialect, a Hive sql-standard pin,
//! and the exact approved catalog, schema, table and complete scalar shape.
pub(super) use super::hive_columns::Field;
use super::{
    Engine, Failure, OrchestrationService, Projection, Review, Scope,
    catalog::{Target, identifier},
    denied,
    hive_columns::{Shape, category},
    metadata::Column,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[cfg(target_os = "linux")]
mod catalog;
#[cfg(target_os = "linux")]
mod protocol;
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

#[derive(Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Pin {
    release: String,
    connector: String,
    node_id: String,
    access_control: String,
    root_sha256: String,
    certificate_sha256: String,
    columns: Vec<Shape>,
}
impl Pin {
    fn valid(&self) -> bool {
        self.release == "0.300"
            && self.connector == "hive-hadoop2"
            && (3..=63).contains(&self.node_id.len())
            && self.node_id.split('-').all(|part| {
                !part.is_empty()
                    && part
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            })
            && self.access_control == "read-only+sql-standard"
            && digest(&self.root_sha256, 64)
            && digest(&self.certificate_sha256, 64)
            && self.root_sha256 != self.certificate_sha256
            && (1..=32).contains(&self.columns.len())
            && self
                .columns
                .iter()
                .all(|s| category(&s.data_type).is_some())
    }
    pub(super) fn session(&self, t: &Target, options: &Value) -> bool {
        let network = &options["networkSettings"];
        self.valid()
            && t.engine == Engine::Presto
            && options["dbSsl"] == true
            && ["dbChProtocol", "dbHttpPort", "dbRedisIndex"]
                .iter()
                .all(|k| options.get(*k).is_none())
            && options["dbDatabase"] == t.schema
            && options["dbCatalog"] == t.database
            && options["dbPrestoDialect"] == "presto"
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
        return Err(serde::de::Error::custom("invalid Presto registration"));
    }
    Ok(Some(pin))
}

// Do not split a TLS coordinator or a principal across registrations.
pub(super) fn overlaps(one: &Target, other: &Target) -> bool {
    one.presto.as_ref().is_some_and(|pin| {
        other.presto.as_ref().is_some_and(|p| {
            p.node_id == pin.node_id || p.certificate_sha256 == pin.certificate_sha256
        }) || other
            .trino
            .as_ref()
            .is_some_and(|p| p.matches_leaf(&pin.certificate_sha256))
            || (one.host.eq_ignore_ascii_case(&other.host)
                && (other.port == one.port
                    || one.principal.eq_ignore_ascii_case(&other.principal)
                    || other.presto.is_some()
                    || other.trino.is_some()))
    })
}
pub(super) fn approved(t: &Target) -> Result<&Pin, Failure> {
    let pin = t
        .presto
        .as_ref()
        .filter(|p| p.valid())
        .ok_or(Failure::Permissions)?;
    if t.engine != Engine::Presto
        || t.server_major != 300
        || t.starrocks.is_some()
        || t.trino.is_some()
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
        || ![&t.principal, &t.database, &t.schema, &t.table]
            .iter()
            .all(|v| identifier(v) && !v.starts_with("pg_"))
        || !t.principal.starts_with("ps_")
        || !(4..=32).contains(&t.principal.len())
        || [&t.database, &t.schema].iter().any(|s| {
            matches!(
                s.as_str(),
                "default"
                    | "system"
                    | "information_schema"
                    | "mysql"
                    | "sys"
                    | "jmx"
                    | "tpcds"
                    | "tpch"
            )
        })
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
    read_only_transaction: bool,
    single_coordinator: bool,
    acknowledge_select_grant: bool,
    presto_owner: String,
    target_ref: String,
    database: String,
    schema: String,
    table: String,
    columns: Vec<String>,
    presto: Pin,
}

pub(super) fn consent<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Consent>, D::Error> {
    Consent::deserialize(d).map(Some)
}

pub(super) fn confirm(
    owner: &OrchestrationService,
    review: &Review,
    choice: Option<&Consent>,
) -> super::Result<Option<String>> {
    if review.access.scope != Scope::PrestoColumns {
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
        || !choice.read_only_transaction
        || !choice.single_coordinator
        || !choice.acknowledge_select_grant
        || choice.target_ref != reference
        || choice.database != t.database
        || choice.schema != t.schema
        || choice.table != t.table
        || choice.columns != t.columns
        || &choice.presto != approved(t).map_err(|_| denied())?
    {
        return Err(denied());
    }
    remote.selection_grant.as_ref().ok_or_else(denied)?.accept(
        owner,
        Scope::PrestoColumns,
        &choice.presto_owner,
    )?;
    Ok(Some(reference))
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
            json!({"operationId":operation,"action":super::PRESTO,"catalog":t.database,"schema":t.schema,"table":t.table,"columns":self.columns}),
        )
    }
}

pub(super) fn bound(review: &Review, projection: &Projection) -> bool {
    match projection {
        Projection::PrestoColumns(value) => {
            review.access.scope == Scope::PrestoColumns
                && value.ticket.as_str() == review.token
                && review
                    .remote()
                    .is_ok_and(|r| r.source.target.digest() == value.reference)
        }
        _ => review.access.scope != Scope::PrestoColumns,
    }
}

#[cfg(all(test, target_os = "linux"))]
pub(super) fn example() -> Value {
    json!({"id":"ps_geometry","sessionId":"feab64e5-9bdb-43ec-b9dd-c92a5154e97f","credentialId":"9cb3e4a7-a9f4-4400-88c8-0adb1ec84786","engine":"presto",
    "environment":"test","classification":"internal","host":"presto.invalid","port":8443,"database":"sandbox","principal":"ps_reader","serverMajor":300,"schema":"geometry","table":"shapes",
    "columns":["shape_id","name"],"presto":{
        "release":"0.300","connector":"hive-hadoop2","nodeId":"qa-coordinator","accessControl":"read-only+sql-standard","rootSha256":"b".repeat(64),"certificateSha256":"c".repeat(64),
        "columns":[{"dataType":"bigint","nullable":true},{"dataType":"varchar","nullable":true}]
    }})
}
