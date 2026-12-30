//! One service-side login for an approved, public, read-only table.
//! Desktop credentials authorize this metadata service only.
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
mod binding;
#[cfg(target_os = "linux")]
mod protocol;
#[cfg(target_os = "linux")]
mod transport;
#[cfg(target_os = "linux")]
pub(super) use binding::{Binding, bind};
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
fn name(s: &str) -> bool {
    identifier(s)
        && s.len() <= 30
        && !["sys", "ora_", "pg_", "cdb_", "pdb_", "v_"]
            .iter()
            .any(|prefix| s.starts_with(prefix))
        && !matches!(
            s,
            "admin"
                | "system"
                | "public"
                | "outln"
                | "xdb"
                | "dbsnmp"
                | "guest"
                | "hr"
                | "audsys"
                | "ctsys"
                | "anonymous"
        )
}
fn date(s: &str) -> bool {
    use chrono::NaiveDateTime;
    s.len() == 19
        && NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S")
            .is_ok_and(|x| x.format("%Y-%m-%d %H:%M:%S").to_string() == s)
}
fn release(s: &str) -> bool {
    let parts: Vec<_> = s.split('.').collect();
    matches!(parts.as_slice(),["19",ru,"0","0","0"] if ru.parse::<u16>().is_ok_and(|n|(20..=99).contains(&n)&&n.to_string()==*ru))
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Shape {
    data_type: String,
    max_bytes: u16,
    precision: u8,
    nullable: bool,
}
impl Shape {
    fn category(&self) -> Option<&'static str> {
        Some(
            match (self.data_type.as_str(), self.max_bytes, self.precision) {
                ("number", 22, 1..=18) => "integer",
                ("varchar2", 1..=4000, 0) | ("char", 1..=2000, 0) => "text",
                ("date", 7, 0) => "temporal",
                _ => return None,
            },
        )
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Pin {
    release: String,
    service_id: String,
    session_port: u16,
    root_sha256: String,
    certificate_sha256: String,
    token_sha256: String,
    database_root_sha256: String,
    db_unique_name: String,
    instance_name: String,
    pdb_name: String,
    user_id: u32,
    owner_id: u32,
    object_id: u32,
    data_object_id: u32,
    created_at: String,
    last_ddl_at: String,
    columns: Vec<Shape>,
}
impl Pin {
    fn valid(&self) -> bool {
        let hashes = [
            &self.root_sha256,
            &self.certificate_sha256,
            &self.token_sha256,
            &self.database_root_sha256,
        ];
        release(&self.release)
            && self.session_port == 2484
            && uuid::Uuid::parse_str(&self.service_id).is_ok_and(|id| {
                id.to_string() == self.service_id
                    && id.get_version_num() == 4
                    && id.get_variant() == uuid::Variant::RFC4122
            })
            && hashes.iter().all(|hash| digest(hash))
            && hashes.into_iter().collect::<BTreeSet<_>>().len() == 4
            && name(&self.db_unique_name)
            && name(&self.instance_name)
            && self.instance_name.len() <= 16
            && name(&self.pdb_name)
            && [
                self.user_id,
                self.owner_id,
                self.object_id,
                self.data_object_id,
            ]
            .into_iter()
            .all(|n| n > 0)
            && self.user_id != self.owner_id
            && date(&self.created_at)
            && date(&self.last_ddl_at)
            && self.created_at <= self.last_ddl_at
            && (1..=32).contains(&self.columns.len())
            && self.columns.iter().all(|c| c.category().is_some())
    }
    pub(super) fn session_port(&self) -> u16 {
        self.session_port
    }
    pub(super) fn session(&self, t: &Target, options: &Value) -> bool {
        self.valid()
            && t.engine == Engine::Oracle
            && options["dbSsl"] == true
            && options["dbDatabase"] == t.database
            && [
                "dbChProtocol",
                "dbInstance",
                "dbHttpPort",
                "dbRedisIndex",
                "dbCatalog",
                "dbPrestoDialect",
                "instanceName",
                "wallet",
                "tnsAdmin",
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
            .all(|k| options.get(*k).is_none_or(|v| v.is_null() || v == ""))
            && ["remoteForwards", "dynamicForwards"].iter().all(|k| {
                options["networkSettings"]
                    .get(*k)
                    .is_none_or(|v| v.as_array().is_some_and(Vec::is_empty))
            })
    }
}
pub(super) fn requested<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Pin>, D::Error> {
    let pin = Pin::deserialize(d)?;
    if !pin.valid() {
        return Err(serde::de::Error::custom(
            "invalid Oracle reader registration",
        ));
    }
    Ok(Some(pin))
}
pub(super) fn overlaps(one: &Target, other: &Target) -> bool {
    one.oracle.as_ref().is_some_and(|p| {
        (one.host.eq_ignore_ascii_case(&other.host)
            && (one.port == other.port
                || p.session_port == other.port
                || one.principal.eq_ignore_ascii_case(&other.principal)
                || other.oracle.is_some()))
            || other.oracle.as_ref().is_some_and(|o| {
                p.service_id == o.service_id
                    || p.certificate_sha256 == o.certificate_sha256
                    || p.token_sha256 == o.token_sha256
                    || p.db_unique_name == o.db_unique_name
                    || p.database_root_sha256 == o.database_root_sha256
            })
    })
}
pub(super) fn approved(t: &Target) -> Result<&Pin, Failure> {
    let pin = t
        .oracle
        .as_ref()
        .filter(|p| p.valid())
        .ok_or(Failure::Permissions)?;
    if t.engine != Engine::Oracle
        || t.server_major != 19
        || t.port != 9443
        || t.sqlserver.is_some()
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
        || t.host.len() > 63
        || !t.host.contains('.')
        || t.host.contains(':')
        || !t
            .host
            .rsplit('.')
            .next()
            .is_some_and(|last| last.bytes().any(|b| b.is_ascii_lowercase()))
        || ![&t.principal, &t.database, &t.schema, &t.table]
            .iter()
            .all(|s| name(s))
        || !t.principal.starts_with("or_")
        || t.principal.len() < 4
        || t.schema == t.principal
        || t.columns.len() != pin.columns.len()
        || !t.columns.iter().all(|s| name(s))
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
    use_vault_service_token: bool,
    service_side_login: bool,
    read_only_transaction: bool,
    public_read_grant: bool,
    oracle_owner: String,
    target_ref: String,
    database: String,
    schema: String,
    table: String,
    columns: Vec<String>,
    oracle: Pin,
}
pub(super) fn consent<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Consent>, D::Error> {
    Consent::deserialize(d).map(Some)
}
pub(super) fn confirm(
    owner: &OrchestrationService,
    review: &Review,
    choice: Option<&Consent>,
) -> super::Result<Option<String>> {
    if review.access.scope != Scope::OracleColumns {
        return if choice.is_none() {
            Ok(None)
        } else {
            Err(denied())
        };
    }
    let c = choice.ok_or_else(denied)?;
    let remote = review.remote().map_err(|_| denied())?;
    let t = &remote.source.target;
    let reference = t.digest();
    if remote.source.needs_reader
        || !c.confirmed
        || !c.metadata_only
        || !c.use_vault_service_token
        || !c.service_side_login
        || !c.read_only_transaction
        || !c.public_read_grant
        || c.target_ref != reference
        || c.database != t.database
        || c.schema != t.schema
        || c.table != t.table
        || c.columns != t.columns
        || &c.oracle != approved(t).map_err(|_| denied())?
    {
        return Err(denied());
    }
    remote.selection_grant.as_ref().ok_or_else(denied)?.accept(
        owner,
        Scope::OracleColumns,
        &c.oracle_owner,
    )?;
    Ok(Some(reference))
}

pub(super) struct Observation {
    reference: String,
    operation: String,
    ticket: zeroize::Zeroizing<String>,
    columns: Vec<Column>,
}
impl Observation {
    #[cfg(target_os = "linux")]
    fn checked(ticket: &str, t: &Target, operation: &str) -> Result<Self, Failure> {
        let p = approved(t)?;
        if ticket.is_empty() || operation.is_empty() {
            return Err(Failure::Permissions);
        }
        let columns = t
            .columns
            .iter()
            .zip(&p.columns)
            .map(|(n, col)| {
                Column::checked(
                    n,
                    n.clone(),
                    col.category().ok_or(Failure::Permissions)?,
                    col.nullable,
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            reference: t.digest(),
            operation: operation.into(),
            ticket: zeroize::Zeroizing::new(ticket.to_owned()),
            columns,
        })
    }
    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn sample(ticket: &str, t: &Target, operation: &str) -> Result<Self, Failure> {
        Self::checked(ticket, t, operation)
    }
    pub(super) fn response(&self, t: &Target, operation: &str) -> super::Result<Value> {
        approved(t).map_err(|_| denied())?;
        if self.reference != t.digest() || self.operation != operation {
            return Err(denied());
        }
        Ok(
            json!({"operationId":operation,"action":super::ORACLE,"schema":t.schema,"table":t.table,"columns":self.columns}),
        )
    }
}
pub(super) fn bound(review: &Review, projection: &Projection) -> bool {
    match projection {
        Projection::OracleColumns(o) => {
            review.access.scope == Scope::OracleColumns
                && o.ticket.as_str() == review.token
                && review.remote().is_ok_and(|r| {
                    r.source.target.digest() == o.reference
                        && r.selection_grant.as_ref().is_some_and(|grant| {
                            grant.belongs_to(Scope::OracleColumns, &o.operation)
                        })
                })
        }
        _ => review.access.scope != Scope::OracleColumns,
    }
}

#[cfg(all(test, target_os = "linux"))]
pub(super) fn example() -> Value {
    use sha2::{Digest, Sha256};
    let pin = json!({"release":"19.26.0.0.0","serviceId":"0a1519b0-f3d3-489b-adc9-de71744bdeda","sessionPort":2484,
        "rootSha256":"b".repeat(64),"certificateSha256":"c".repeat(64),"databaseRootSha256":"d".repeat(64),
        "tokenSha256":hex::encode(Sha256::digest("a".repeat(64).as_bytes())),
        "dbUniqueName":"vaultdb","instanceName":"qa1","pdbName":"pdbdemo","userId":122,"ownerId":123,
        "objectId":41679046,"dataObjectId":41679047,"createdAt":"2026-01-02 03:04:05","lastDdlAt":"2026-01-02 03:05:06",
        "columns":[{"dataType":"number","maxBytes":22,"precision":9,"nullable":false},{"dataType":"varchar2","maxBytes":48,"precision":0,"nullable":true}]});
    json!({"id":"or_geometry","sessionId":"feab64e5-9bdb-43ec-b9dd-c92a5154e97f","credentialId":"9cb3e4a7-a9f4-4400-88c8-0adb1ec84786","engine":"oracle",
        "environment":"test","classification":"internal","host":"oracle.invalid","port":9443,"database":"sandbox","principal":"or_reader","serverMajor":19,"schema":"geometry","table":"shapes",
        "columns":["shape_id","name"],"oracle":pin})
}
