//! ClickHouse has a distinct HTTP endpoint in each saved session. The
//! dedicated principal, complete schema contract and both ports are pinned.
//! Neither the native client nor the ordinary SQL pool participates.
use super::{
    Engine, Failure, OrchestrationService, Projection, Review, Scope,
    catalog::{Target, identifier},
    denied,
    metadata::Column,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use uuid::Uuid;

#[cfg(target_os = "linux")]
mod catalog;
#[cfg(target_os = "linux")]
mod transport;
#[cfg(all(test, target_os = "linux"))]
pub(super) use transport::cancel_probe;
#[cfg(target_os = "linux")]
pub(super) use transport::read;

fn identity(s: &str) -> bool {
    Uuid::parse_str(s).is_ok_and(|id| {
        id.to_string() == s
            && id.get_version_num() == 4
            && id.get_variant() == uuid::Variant::RFC4122
    })
}
fn digest(s: &str, n: usize) -> bool {
    s.len() == n
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        && s.bytes().any(|b| b != b'0')
}
fn version(s: &str) -> bool {
    let parts = s.split('.').collect::<Vec<_>>();
    matches!(parts.as_slice(), ["26", "3", _, _])
        && parts[2..]
            .iter()
            .all(|s| s.len() <= 5 && s.parse::<u16>().is_ok_and(|v| v > 0 && v.to_string() == *s))
}
fn category(kind: &str) -> Option<(&'static str, bool)> {
    let inner = kind
        .strip_prefix("Nullable(")
        .and_then(|s| s.strip_suffix(')'));
    let group = match inner.unwrap_or(kind) {
        "String" => "text",
        "UUID" => "uuid",
        "Bool" => "boolean",
        "Int8" | "Int16" | "Int32" | "Int64" | "UInt8" | "UInt16" | "UInt32" | "UInt64" => {
            "integer"
        }
        "Float32" | "Float64" => "number",
        "Date" | "Date32" | "DateTime" => "temporal",
        _ => return None,
    };
    Some((group, inner.is_some()))
}

#[derive(Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Pin {
    release: String,
    session_port: u16,
    root_sha256: String,
    certificate_sha256: String,
    server_uuid: String,
    database_uuid: String,
    table_uuid: String,
    metadata_version: u32,
    reader_profile: String,
    column_types: Vec<String>,
}
impl Pin {
    fn valid(&self) -> bool {
        let ids = [&self.server_uuid, &self.database_uuid, &self.table_uuid];
        version(&self.release)
            && matches!(self.session_port, 9000 | 9440)
            && ids.iter().all(|s| identity(s))
            && ids.into_iter().collect::<BTreeSet<_>>().len() == 3
            && self
                .reader_profile
                .strip_prefix("taomni_ro_")
                .is_some_and(|v| digest(v, 32))
            && digest(&self.root_sha256, 64)
            && digest(&self.certificate_sha256, 64)
            && self.root_sha256 != self.certificate_sha256
            && (1_500_000_000..=4_102_444_800).contains(&self.metadata_version)
            && (1..=32).contains(&self.column_types.len())
            && self.column_types.iter().all(|k| category(k).is_some())
    }
    pub(super) fn session_port(&self) -> u16 {
        self.session_port
    }
    pub(super) fn session(&self, t: &Target, options: &Value) -> bool {
        let network = &options["networkSettings"];
        self.valid()
            && t.engine == Engine::Clickhouse
            && options["dbSsl"] == true
            && options["dbChProtocol"] == "HTTP"
            && options["dbDatabase"] == t.database
            && options["dbHttpPort"] == t.port.to_string()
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
        return Err(serde::de::Error::custom("invalid ClickHouse registration"));
    }
    Ok(Some(pin))
}
pub(super) fn reused_profile(one: &Target, other: &Target) -> bool {
    one.clickhouse
        .as_ref()
        .zip(other.clickhouse.as_ref())
        .is_some_and(|(one, other)| one.reader_profile == other.reader_profile)
}
pub(super) fn same_instance(one: &Target, other: &Target) -> bool {
    // A dedicated ClickHouse reader cannot also be a SQL login on
     // another port of the same host. The caller already matched principals.
     if (one.clickhouse.is_some() || other.clickhouse.is_some())
         && one.host.eq_ignore_ascii_case(&other.host)
     {
         return true;
     }
     one.clickhouse
        .as_ref()
        .zip(other.clickhouse.as_ref())
        .is_some_and(|(one, other)| {
            one.server_uuid == other.server_uuid
                || one.certificate_sha256 == other.certificate_sha256
        })
}
pub(super) fn approved(t: &Target) -> Result<&Pin, Failure> {
    let pin = t
        .clickhouse
        .as_ref()
        .filter(|p| p.valid())
        .ok_or(Failure::Permissions)?;
    if t.engine != Engine::Clickhouse
        || t.server_major != 26
        || t.schema != t.database
        || t.mysql.is_some()
        || t.mariadb.is_some()
        || t.panwei.is_some()
        || t.foreign_key.is_some()
        || t.relation_stats.is_some()
        || !t.indexes.is_empty()
        || !t.mysql_indexes.is_empty()
        || t.redis.is_some()
        || t.hbase.is_some()
        || t.ssh.is_some()
        || t.object.is_some()
        || t.port < 1024
        || matches!(t.port, 8123 | 9000 | 9440)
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
        || !t.principal.starts_with("ch_")
        || !(4..=32).contains(&t.principal.len())
        || matches!(
            t.database.as_str(),
            "default" | "system" | "information_schema" | "mysql"
        )
        || t.columns.len() != pin.column_types.len()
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
    clickhouse_owner: String,
    target_ref: String,
    database: String,
    schema: String,
    table: String,
    columns: Vec<String>,
    clickhouse: Pin,
}

pub(super) fn consent<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Consent>, D::Error> {
    Consent::deserialize(d).map(Some)
}

pub(super) fn confirm(
    owner: &OrchestrationService,
    review: &Review,
    choice: Option<&Consent>,
) -> super::Result<Option<String>> {
    if review.access.scope != Scope::ClickhouseColumns {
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
        || &choice.clickhouse != approved(t).map_err(|_| denied())?
    {
        return Err(denied());
    }
    remote.selection_grant.as_ref().ok_or_else(denied)?.accept(
        owner,
        Scope::ClickhouseColumns,
        &choice.clickhouse_owner,
    )?;
    Ok(Some(reference))
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Field {
    pub name: String,
    pub position: usize,
    pub sql_type: String,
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
                if row.position != i + 1 || row.sql_type != pin.column_types[i] {
                    return Err(Failure::Permissions);
                }
                let (category, nullable) = category(&row.sql_type).ok_or(Failure::Failed)?;
                Column::checked(&t.columns[i], row.name, category, nullable)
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
            json!({"operationId":operation,"action":super::CLICKHOUSE,"schema":t.schema,"table":t.table,"columns":self.columns}),
        )
    }
}

pub(super) fn bound(review: &Review, projection: &Projection) -> bool {
    match projection {
        Projection::ClickhouseColumns(value) => {
            review.access.scope == Scope::ClickhouseColumns
                && value.ticket.as_str() == review.token
                && review
                    .remote()
                    .is_ok_and(|r| r.source.target.digest() == value.reference)
        }
        _ => review.access.scope != Scope::ClickhouseColumns,
    }
}

#[cfg(all(test, target_os = "linux"))]
pub(super) fn example() -> Value {
    json!({"id":"ch_geometry","sessionId":"feab64e5-9bdb-43ec-b9dd-c92a5154e97f","credentialId":"9cb3e4a7-a9f4-4400-88c8-0adb1ec84786","engine":"clickhouse",
    "environment":"test","classification":"internal","host":"catalog.invalid","port":8443,"database":"geometry","principal":"ch_reader","serverMajor":26,"schema":"geometry","table":"shapes",
    "columns":["shape_id","name"],"clickhouse":{
        "release":"26.3.1.5","sessionPort":9000,"rootSha256":"b".repeat(64),"certificateSha256":"c".repeat(64),
        "serverUuid":"84040078-3b27-408d-96b5-09fb4e05801c","databaseUuid":"554255bb-abd2-44a1-bf26-19631f40af7e","tableUuid":"90148039-ec9c-42be-a02d-83439d909d39",
        "metadataVersion":1775433600,"readerProfile":format!("taomni_ro_{}","d".repeat(32)),"columnTypes":["UInt64","Nullable(String)"]
    }})
}
