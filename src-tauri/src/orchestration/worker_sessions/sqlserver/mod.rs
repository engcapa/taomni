//! A dedicated SQL Server 2022 Developer database and one metadata-only user.
//! Never inherit the interactive client's connection or certificate policy.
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
mod policy;
#[cfg(target_os = "linux")]
mod prelogin;
#[cfg(target_os = "linux")]
mod transport;
#[cfg(target_os = "linux")]
mod trust;
#[cfg(all(test, target_os = "linux"))]
pub(super) use transport::cancel_probe;
#[cfg(target_os = "linux")]
pub(super) use transport::read;

fn digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        && s.bytes().any(|b| b != b'0')
}
fn version(s: &str) -> bool {
    let parts: Vec<_> = s.split('.').collect();
    matches!(parts.as_slice(),["16","0",build,patch] if
    build.parse::<u16>().is_ok_and(|n|n>=1000 && n.to_string()==*build)
    && patch.parse::<u16>().is_ok_and(|n|n.to_string()==*patch))
}
fn date(s: &str) -> bool {
    use chrono::NaiveDateTime;
    s.len() == 23
        && NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S%.3f")
            .is_ok_and(|dt| dt.format("%Y-%m-%d %H:%M:%S%.3f").to_string() == s)
}
fn public_name(s: &str) -> bool {
    identifier(s)
        && !s.starts_with("pg_")
        && !s.starts_with("sys")
        && !s.starts_with("ms_")
        && !matches!(
            s,
            "master"
                | "tempdb"
                | "msdb"
                | "model"
                | "information_schema"
                | "dbo"
                | "guest"
                | "public"
                | "sa"
        )
}

#[derive(Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Shape {
    data_type: String,
    max_bytes: u16,
    nullable: bool,
}
impl Shape {
    fn category(&self) -> Option<&'static str> {
        Some(match (self.data_type.as_str(), self.max_bytes) {
            ("tinyint", 1) | ("smallint", 2) | ("int", 4) | ("bigint", 8) => "integer",
            ("varchar", 1..=8000) => "text",
            ("nvarchar", n @ 2..=8000) if n % 2 == 0 => "text",
            ("bit", 1) => "boolean",
            ("date", 3) => "temporal",
            _ => return None,
        })
    }
}
#[derive(Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Pin {
    release: String,
    server_name: String,
    root_sha256: String,
    login_sid_sha256: String,
    broker_guid: String,
    database_id: u16,
    object_id: i32,
    created_at: String,
    modified_at: String,
    columns: Vec<Shape>,
}
impl Pin {
    fn valid(&self) -> bool {
        version(&self.release)
            && (1..=63).contains(&self.server_name.len())
            && self
                .server_name
                .split('-')
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric()))
            && digest(&self.root_sha256)
            && digest(&self.login_sid_sha256)
            && self.login_sid_sha256 != self.root_sha256
            && uuid::Uuid::parse_str(&self.broker_guid)
                .is_ok_and(|id| !id.is_nil() && id.to_string() == self.broker_guid)
            && (5..=32767).contains(&self.database_id)
            && self.object_id > 0
            && date(&self.created_at)
            && date(&self.modified_at)
            && self.modified_at >= self.created_at
            && (1..=32).contains(&self.columns.len())
            && self.columns.iter().all(|s| s.category().is_some())
    }
    pub(super) fn session(&self, t: &Target, options: &Value) -> bool {
        let network = &options["networkSettings"];
        self.valid()
            && t.engine == Engine::Sqlserver
            && options["dbSsl"] == true
            && options["dbDatabase"] == t.database
            && [
                "dbChProtocol",
                "dbHttpPort",
                "dbRedisIndex",
                "dbCatalog",
                "dbPrestoDialect",
                "instanceName",
                "dbInstance",
                "connectionString",
                "trustServerCertificate",
                "dbTrustServerCertificate",
                "integratedSecurity",
                "dbDriver",
            ]
            .iter()
            .all(|k| options.get(*k).is_none())
            && [
                "proxyCommand",
                "jumpSessionId",
                "privateKey",
                "privateKeyRef",
                "passphraseRef",
                "keyPassphrase",
            ]
            .iter()
            .all(|key| options.get(*key).is_none_or(|v| v.is_null() || v == ""))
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
        return Err(serde::de::Error::custom("invalid SQL Server registration"));
    }
    Ok(Some(pin))
}
pub(super) fn overlaps(one: &Target, other: &Target) -> bool {
    one.sqlserver.as_ref().is_some_and(|p| {
        (one.host.eq_ignore_ascii_case(&other.host)
            && (other.port == one.port
                || one.principal.eq_ignore_ascii_case(&other.principal)
                || other.sqlserver.is_some()))
            || other.sqlserver.as_ref().is_some_and(|o| {
                p.root_sha256 == o.root_sha256
                    || p.login_sid_sha256 == o.login_sid_sha256
                    || p.broker_guid == o.broker_guid
                    || p.server_name.eq_ignore_ascii_case(&o.server_name)
            })
    })
}
pub(super) fn approved(t: &Target) -> Result<&Pin, Failure> {
    let pin = t
        .sqlserver
        .as_ref()
        .filter(|v| v.valid())
        .ok_or(Failure::Permissions)?;
    if t.engine != Engine::Sqlserver
        || t.server_major != 16
        || t.port != 1433
        || t.trino.is_some()
        || t.presto.is_some()
        || t.starrocks.is_some()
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
            .all(|v| public_name(v))
        || !t.principal.starts_with("sq_")
        || !(4..=32).contains(&t.principal.len())
        || t.columns.len() != pin.columns.len()
        || !t.columns.iter().all(|n| identifier(n))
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
    use_tls_with_vault: bool,
    read_only_database: bool,
    dedicated_root: bool,
    view_definition_only: bool,
    sqlserver_owner: String,
    target_ref: String,
    database: String,
    schema: String,
    table: String,
    columns: Vec<String>,
    sqlserver: Pin,
}

pub(super) fn consent<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Consent>, D::Error> {
    Consent::deserialize(d).map(Some)
}

pub(super) fn confirm(
    owner: &OrchestrationService,
    review: &Review,
    choice: Option<&Consent>,
) -> super::Result<Option<String>> {
    if review.access.scope != Scope::SqlserverColumns {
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
        || !choice.use_tls_with_vault
        || !choice.read_only_database
        || !choice.dedicated_root
        || !choice.view_definition_only
        || choice.target_ref != reference
        || choice.database != t.database
        || choice.schema != t.schema
        || choice.table != t.table
        || choice.columns != t.columns
        || &choice.sqlserver != approved(t).map_err(|_| denied())?
    {
        return Err(denied());
    }
    remote.selection_grant.as_ref().ok_or_else(denied)?.accept(
        owner,
        Scope::SqlserverColumns,
        &choice.sqlserver_owner,
    )?;
    Ok(Some(reference))
}

#[cfg(target_os = "linux")]
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Field {
    pub name: String,
    pub position: usize,
    pub sql_type: String,
    pub max_bytes: u16,
    pub nullable: bool,
}
pub(super) struct Observation {
    reference: String,
    ticket: zeroize::Zeroizing<String>,
    columns: Vec<Column>,
    #[cfg(target_os = "linux")]
    trust: trust::Evidence,
}
impl Observation {
    fn current(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            self.trust.current()
        }
        #[cfg(not(target_os = "linux"))]
        {
            false
        }
    }

    #[cfg(target_os = "linux")]
    fn verify(
        ticket: &str,
        t: &Target,
        rows: Vec<Field>,
        trust: trust::Evidence,
    ) -> Result<Self, Failure> {
        let pin = approved(t)?;
        if !trust.current() || ticket.is_empty() || rows.len() != t.columns.len() {
            return Err(Failure::Permissions);
        }
        let columns = rows
            .into_iter()
            .enumerate()
            .map(|(i, row)| {
                if row.position != i + 1
                    || row.sql_type != pin.columns[i].data_type
                    || row.max_bytes != pin.columns[i].max_bytes
                    || row.nullable != pin.columns[i].nullable
                {
                    return Err(Failure::Permissions);
                }
                let category = pin.columns[i].category().ok_or(Failure::Failed)?;
                Column::checked(&t.columns[i], row.name, category, row.nullable)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            reference: t.digest(),
            ticket: zeroize::Zeroizing::new(ticket.to_owned()),
            columns,
            trust,
        })
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn sample(ticket: &str, t: &Target, rows: Vec<Field>) -> Result<Self, Failure> {
        Self::verify(ticket, t, rows, trust::Evidence::Synthetic)
    }

    pub(super) fn response(&self, t: &Target, operation: &str) -> super::Result<Value> {
        approved(t).map_err(|_| denied())?;
        if !self.current() || self.reference != t.digest() {
            return Err(denied());
        }
        Ok(
            json!({"operationId":operation,"action":super::SQLSERVER,"database":t.database,"schema":t.schema,"table":t.table,"columns":self.columns}),
        )
    }
}

pub(super) fn bound(review: &Review, projection: &Projection) -> bool {
    match projection {
        Projection::SqlserverColumns(value) => {
            value.current()
                && review.access.scope == Scope::SqlserverColumns
                && value.ticket.as_str() == review.token
                && review
                    .remote()
                    .is_ok_and(|r| r.source.target.digest() == value.reference)
        }
        _ => review.access.scope != Scope::SqlserverColumns,
    }
}

#[cfg(all(test, target_os = "linux"))]
pub(super) fn example() -> Value {
    json!({"id":"sq_geometry","sessionId":"feab64e5-9bdb-43ec-b9dd-c92a5154e97f","credentialId":"9cb3e4a7-a9f4-4400-88c8-0adb1ec84786","engine":"sqlserver",
    "environment":"test","classification":"internal","host":"sql.invalid","port":1433,"database":"sandbox","principal":"sq_reader","serverMajor":16,"schema":"geometry","table":"shapes",
    "columns":["shape_id","name"],"sqlserver":{
        "release":"16.0.4245.2","serverName":"QA-SQL","rootSha256":"b".repeat(64),"loginSidSha256":"c".repeat(64),
        "brokerGuid":"da7f5056-11d9-41d3-bc96-65d9d56879d0","databaseId":5,"objectId":41679046,
        "createdAt":"2026-01-02 03:04:05.000","modifiedAt":"2026-01-02 03:05:06.003",
        "columns":[{"dataType":"int","maxBytes":4,"nullable":false},{"dataType":"nvarchar","maxBytes":96,"nullable":true}]
    }})
}
