//! Host-selected, explicitly classified targets. Saved connection metadata
//! and a typed Vault reference are checked again before each one-shot use.
use super::{Engine, OrchestrationService, Result, Scope, denied, unavailable};
use crate::{
    runtime::sqlite_revision::SqliteRevision,
    vault::{Vault, VaultRouteRevision, VaultStateKind},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    sync::{Arc, Weak},
};
use zeroize::Zeroizing;

pub(super) const CONFIG: &str = "TAOMNI_ORCH_DATABASE_CATALOG";
const LIMIT: usize = 32;

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Target {
    pub id: String,
    session_id: String,
    credential_id: String,
    pub engine: Engine,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mysql: Option<MysqlPin>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::mariadb::requested"
    )]
    pub mariadb: Option<super::mariadb::Pin>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::panwei::requested"
    )]
    pub panwei: Option<super::panwei::Pin>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::clickhouse::requested"
    )]
    pub clickhouse: Option<super::clickhouse::Pin>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::starrocks::requested"
    )]
    pub starrocks: Option<super::starrocks::Pin>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::trino::requested"
    )]
    pub trino: Option<super::trino::Pin>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::presto::requested"
    )]
    pub presto: Option<super::presto::Pin>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::sqlserver::requested"
    )]
    pub sqlserver: Option<super::sqlserver::Pin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redis: Option<RedisPin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hbase: Option<super::hbase::Pin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh: Option<super::ssh::Pin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<super::objects::Pin>,
    pub environment: String,
    classification: String,
    pub host: String,
    pub port: u16,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub database: String,
    pub principal: String,
    #[serde(default)]
    pub server_major: u16,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub schema: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub table: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub columns: Vec<String>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "super::indexes::requested"
    )]
    pub indexes: Vec<String>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "super::indexes::mysql_requested"
    )]
    pub mysql_indexes: Vec<super::indexes::MysqlIndex>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::foreign_key::requested"
    )]
    pub foreign_key: Option<super::foreign_key::Pin>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::relation_stats::requested"
    )]
    pub relation_stats: Option<super::relation_stats::Pin>,
}

#[path = "mysql_pin.rs"]
mod mysql_pin;
#[path = "catalog_session.rs"]
mod session;
use mysql_pin::MysqlPin;

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub(super) enum RedisProjection {
    Keys,
    Boolean,
    Counters,
    #[serde(rename = "hashFlags")]
    HashFlags,
    #[serde(rename = "setMembers")]
    SetMembers,
}

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct RedisPin {
    pub projection: RedisProjection,
    pub server_version: String,
    pub run_id: String,
    pub keys: Vec<String>,
    pub database_index: u8,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::redis::public_hash"
    )]
    pub public_hash: Option<super::redis::HashSpec>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::redis::public_set"
    )]
    pub public_set: Option<super::redis::SetSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_sha256: Option<String>,
}
impl RedisPin {
    fn valid(&self, major: u16) -> bool {
        let version = self.server_version.split('.').collect::<Vec<_>>();
        (7..=8).contains(&major)
            && self.database_index == 0
            && super::redis::hash_scope(self)
            && super::redis::set_scope(self)
            && version.len() == 3
            && version[0] == major.to_string()
            && version
                .iter()
                .all(|s| !s.is_empty() && s.len() <= 3 && s.bytes().all(|b| b.is_ascii_digit()))
            && lower_hex(&self.run_id, 40)
            && self
                .root_sha256
                .as_deref()
                .is_none_or(|value| lower_hex(value, 64))
            && (1..=16).contains(&self.keys.len())
            && (self.projection != RedisProjection::Boolean || self.keys.len() == 1)
            && self.keys.iter().collect::<BTreeSet<_>>().len() == self.keys.len()
            && self
                .keys
                .iter()
                .all(|key| key.len() <= 128 && key.split(':').all(identifier))
    }
}
fn lower_hex(v: &str, n: usize) -> bool {
    v.len() == n
        && v.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

pub(super) fn identifier(s: &str) -> bool {
    (1..=63).contains(&s.len())
        && s.as_bytes()[0].is_ascii_lowercase()
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}

pub(super) fn host(name: &str) -> bool {
    if name.parse::<std::net::IpAddr>().is_ok() {
        return true;
    }
    !name.is_empty()
        && name.len() <= 253
        && name.split('.').all(|part| {
            !part.is_empty()
                && part.len() <= 63
                && !part.starts_with('-')
                && !part.ends_with('-')
                && part
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        })
        && name.bytes().any(|c| c.is_ascii_lowercase())
}

fn uuid(s: &str) -> bool {
    uuid::Uuid::parse_str(s).is_ok_and(|id| !id.is_nil() && id.to_string() == s)
}

impl Target {
    pub(super) fn scope(&self) -> Scope {
        match self.engine {
            Engine::Postgresql if self.relation_stats.is_some() => Scope::PostgresStats,
            Engine::Postgresql if self.foreign_key.is_some() => Scope::PostgresForeignKey,
            Engine::Postgresql if !self.indexes.is_empty() => Scope::PostgresIndexes,
            Engine::Postgresql => Scope::PostgresColumns,
            Engine::Mysql if !self.mysql_indexes.is_empty() => Scope::MysqlIndexes,
            Engine::Mysql => Scope::MysqlColumns,
            Engine::Mariadb => Scope::MariaColumns,
            Engine::Panweidb => Scope::PanweiColumns,
            Engine::Clickhouse => Scope::ClickhouseColumns,
            Engine::Starrocks => Scope::StarrocksColumns,
            Engine::Trino => Scope::TrinoColumns,
            Engine::Presto => Scope::PrestoColumns,
            Engine::Sqlserver => Scope::SqlserverColumns,
            Engine::Redis => match self.redis.as_ref().map(|pin| pin.projection) {
                Some(RedisProjection::Counters) => Scope::RedisCounters,
                Some(RedisProjection::HashFlags) => Scope::RedisHashFlags,
                Some(RedisProjection::SetMembers) => Scope::RedisSetMembers,
                Some(RedisProjection::Keys) => Scope::RedisKeys,
                Some(RedisProjection::Boolean) | None => Scope::RedisFlag,
            },
            Engine::Hbase => Scope::HbaseFlag,
            Engine::Ssh if self.ssh.as_ref().is_some_and(|pin| pin.health.is_some()) => {
                Scope::TunnelHealth
            }
            Engine::Ssh => Scope::SshRevision,
            Engine::Sftp
                if self
                    .ssh
                    .as_ref()
                    .is_some_and(|pin| pin.public_release.is_some()) =>
            {
                Scope::SftpRelease
            }
            Engine::Sftp if self.ssh.as_ref().is_some_and(|p| p.public_text.is_some()) => {
                Scope::SftpPublicText
            }
            Engine::Sftp => Scope::SftpVerify,
            Engine::S3 | Engine::Azure => self
                .object
                .as_ref()
                .map(super::objects::Pin::scope)
                .unwrap_or(Scope::ObjectSize),
        }
    }
    fn valid(&self) -> bool {
        if self
            .foreign_key
            .as_ref()
            .is_some_and(|pin| !pin.matches(self))
            || self
                .relation_stats
                .as_ref()
                .is_some_and(|pin| !pin.matches(self))
            || (!self.indexes.is_empty() && self.engine != Engine::Postgresql)
            || (!self.mysql_indexes.is_empty()
                && (self.engine != Engine::Mysql || !super::indexes::mysql_supported(self)))
            || self.engine.remote() != self.ssh.is_some()
            || self.engine.storage() != self.object.is_some()
            || (self.engine == Engine::Hbase) != self.hbase.is_some()
            || (self.engine == Engine::Mariadb) != self.mariadb.is_some()
            || (self.engine == Engine::Panweidb) != self.panwei.is_some()
            || (self.engine == Engine::Clickhouse) != self.clickhouse.is_some()
            || (self.engine == Engine::Starrocks) != self.starrocks.is_some()
            || (self.engine == Engine::Trino) != self.trino.is_some()
            || (self.engine == Engine::Presto) != self.presto.is_some()
            || (self.engine == Engine::Sqlserver) != self.sqlserver.is_some()
        {
            return false;
        }
        let qualified = match self.engine {
            Engine::S3 | Engine::Azure => {
                self.mysql.is_none()
                    && self.redis.is_none()
                    && self.server_major == 0
                    && self.database.is_empty()
                    && self.schema.is_empty()
                    && self.table.is_empty()
                    && self.columns.is_empty()
                    && self.object.as_ref().is_some_and(|pin| pin.valid(self))
            }
            Engine::Ssh | Engine::Sftp => {
                self.mysql.is_none()
                    && self.redis.is_none()
                    && self.server_major == 0
                    && self.database.is_empty()
                    && self.schema.is_empty()
                    && self.table.is_empty()
                    && self.columns.is_empty()
                    && !matches!(self.principal.as_str(), "root" | "admin" | "administrator")
                    && self.principal.len() <= 32
                    && self.ssh.as_ref().is_some_and(|pin| pin.valid(self.engine))
                    && (self.scope() != Scope::TunnelHealth || self.principal == "taomni_preview")
                    && self.authenticator_id().is_none_or(|id| {
                        id != self.credential_id
                            && id != self.session_id
                            && self.account_label().len() <= 256
                    })
            }
            Engine::Hbase => self.hbase.as_ref().is_some_and(|p| p.valid(self)),
            Engine::Redis => {
                self.mysql.is_none()
                    && self.database.is_empty()
                    && self.schema.is_empty()
                    && self.table.is_empty()
                    && self.columns.is_empty()
                    && self.principal != "default"
                    && (self.scope() != Scope::RedisHashFlags || super::redis::dedicated(self))
                    && (self.scope() != Scope::RedisSetMembers || super::redis::dedicated_set(self))
                    && self
                        .redis
                        .as_ref()
                        .is_some_and(|pin| pin.valid(self.server_major))
            }
            Engine::Postgresql => self.mysql.is_none() && (14..=18).contains(&self.server_major),
            Engine::Mariadb => super::mariadb::approved(self).is_ok(),
            Engine::Panweidb => super::panwei::approved(self).is_ok(),
            Engine::Clickhouse => super::clickhouse::approved(self).is_ok(),
            Engine::Starrocks => super::starrocks::approved(self).is_ok(),
            Engine::Trino => super::trino::approved(self).is_ok(),
            Engine::Presto => super::presto::approved(self).is_ok(),
            Engine::Sqlserver => super::sqlserver::approved(self).is_ok(),
            Engine::Mysql => {
                self.server_major == 8
                    && self.schema == self.database
                    && !matches!(
                        self.database.as_str(),
                        "mysql" | "sys" | "performance_schema"
                    )
                    && self.principal != "root"
                    && self.principal.len() <= 32
                    && self.mysql.as_ref().is_some_and(MysqlPin::valid)
            }
        };
        qualified
            && matches!(self.environment.as_str(), "development" | "test")
            && self.classification
                == if matches!(
                    self.scope(),
                    Scope::SftpRelease
                        | Scope::SftpPublicText
                        | Scope::TunnelHealth
                        | Scope::RedisHashFlags
                        | Scope::RedisSetMembers
                ) {
                    "public"
                } else {
                    "internal"
                }
            && uuid(&self.session_id)
            && uuid(&self.credential_id)
            && self.session_id != self.credential_id
            && host(&self.host)
            && self.port > 0
            && identifier(&self.id)
            && (self.engine.storage() || identifier(&self.principal))
            && !self.principal.starts_with("pg_")
            && self.principal != "postgres"
            && (self.engine.remote()
                || self.engine.storage()
                || matches!(self.engine, Engine::Redis | Engine::Hbase)
                || (self.redis.is_none()
                    && [&self.database, &self.schema, &self.table]
                        .iter()
                        .all(|v| identifier(v))
                    && !self.schema.starts_with("pg_")
                    && self.schema != "information_schema"
                    && (self.relation_stats.is_some() || (1..=128).contains(&self.columns.len()))
                    && self.columns.iter().all(|name| identifier(name))
                    && self.columns.iter().collect::<BTreeSet<_>>().len() == self.columns.len()))
    }

    pub(super) fn digest(&self) -> String {
        hex::encode(Sha256::digest(
            json!([
                match self.engine {
                    Engine::Postgresql
                        if self.relation_stats.is_some()
                            || self.foreign_key.is_some()
                            || !self.indexes.is_empty() =>
                        self.scope().policy(),
                    Engine::Postgresql => "worker.session.pg.v1",
                    Engine::Mysql if !self.mysql_indexes.is_empty() => self.scope().policy(),
                    Engine::Mysql => "worker.session.mysql.v1",
                    Engine::Mariadb
                    | Engine::Panweidb
                    | Engine::Clickhouse
                    | Engine::Starrocks
                    | Engine::Trino
                    | Engine::Presto
                    | Engine::Sqlserver => self.scope().policy(),
                    Engine::Hbase
                    | Engine::Redis
                    | Engine::Ssh
                    | Engine::Sftp
                    | Engine::S3
                    | Engine::Azure => self.scope().policy(),
                },
                self
            ])
            .to_string(),
        ))
    }

    pub(super) fn authenticator_id(&self) -> Option<&str> {
        Some(&self.ssh.as_ref()?.authenticator.as_ref()?.account_id)
    }

    pub(super) fn account_label(&self) -> String {
        if self.host.contains(':') {
            format!("{}@[{}]:{}", self.principal, self.host, self.port)
        } else {
            format!("{}@{}:{}", self.principal, self.host, self.port)
        }
    }

    pub(super) fn preview(&self) -> Value {
        if let Some(pin) = &self.object {
            return pin.preview(self);
        }
        if let Some(pin) = &self.ssh {
            if matches!(
                self.scope(),
                Scope::SftpRelease | Scope::SftpPublicText | Scope::TunnelHealth
            ) {
                return json!({"id":self.id,"targetRef":self.digest(),"engine":self.engine,"environment":self.environment,
                    "host":self.host,"port":self.port,"principal":self.principal,"ssh":pin,"classification":self.classification});
            }
            let mut ssh = json!(pin);
            if let Some(auth) = &pin.authenticator {
                ssh["authenticator"] = json!(auth.scheme);
            }
            return json!({"id":self.id,"targetRef":self.digest(),"engine":self.engine,"environment":self.environment,
                "host":self.host,"port":self.port,"principal":self.principal,"ssh":ssh});
        }
        if let Some(pin) = &self.hbase {
            return pin.preview(self);
        }
        if let Some(pin) = &self.redis {
            let mut view = json!({"id":self.id,"targetRef":self.digest(),"engine":self.engine,"environment":self.environment,
                "host":self.host,"port":self.port,"serverMajor":self.server_major,"principal":self.principal,"redis":pin});
            if self.scope().reviewed_redis() {
                view["classification"] = json!(self.classification);
            }
            return view;
        }
        let mut preview = json!({"id":self.id,"targetRef":self.digest(),"engine":self.engine,
            "environment":self.environment,"host":self.host,"port":self.port,"serverMajor":self.server_major,
            "database":self.database,"schema":self.schema,"table":self.table,
            "principal":self.principal,"columns":self.columns});
        if let Some(stats) = &self.relation_stats {
            preview["relationStats"] = json!(stats);
        }
        if let Some(key) = &self.foreign_key {
            preview["foreignKey"] = json!(key);
        }
        if !self.indexes.is_empty() {
            preview["indexes"] = json!(self.indexes);
        }
        if !self.mysql_indexes.is_empty() {
            preview["mysqlIndexes"] = json!(self.mysql_indexes);
        }
        if let Some(pin) = &self.mysql {
            preview["mysql"] = json!(pin)
        }
        if let Some(pin) = &self.mariadb {
            preview["mariadb"] = json!(pin)
        }
        if let Some(pin) = &self.panwei {
            preview["panwei"] = json!(pin)
        }
        if let Some(pin) = &self.clickhouse {
            preview["clickhouse"] = json!(pin)
        }
        if let Some(pin) = &self.starrocks {
            preview["starrocks"] = json!(pin)
        }
        if let Some(pin) = &self.trino {
            preview["trino"] = json!(pin)
        }
        if let Some(pin) = &self.presto {
            preview["presto"] = json!(pin)
        }
        if let Some(pin) = &self.sqlserver {
            preview["sqlserver"] = json!(pin)
        }
        preview
    }

    fn reference(&self) -> String {
        format!("vault:{}", self.credential_id)
    }
}

pub(super) fn parse(raw: &str) -> Result<Vec<Target>> {
    if raw.len() > 128 * 1024 {
        return Err(unavailable());
    }
    let rows: Vec<Target> = serde_json::from_str(raw).map_err(|_| unavailable())?;
    let mut ids = BTreeSet::new();
    let mut accounts = std::collections::BTreeMap::new();
    let mut publications = BTreeSet::new();
    let mut release_sessions = BTreeSet::new();
    if rows.is_empty() || rows.len() > LIMIT {
        return Err(unavailable());
    }
    for target in &rows {
        if !target.valid() || !ids.insert(&target.id) {
            return Err(unavailable());
        }
        if target.scope().bound_selection()
            && rows.iter().any(|other| {
                other.id != target.id
                    && ([&other.session_id, &other.credential_id]
                        .into_iter()
                        .any(|id| id == &target.session_id || id == &target.credential_id)
                        || super::clickhouse::reused_profile(target, other)
                        || super::starrocks::overlaps(target, other)
                        || super::trino::overlaps(target, other)
                        || super::presto::overlaps(target, other)
                        || super::sqlserver::overlaps(target, other)
                        || (other.principal.eq_ignore_ascii_case(&target.principal)
                            && ((other.host.eq_ignore_ascii_case(&target.host)
                                && other.port == target.port)
                                || super::mariadb::same_instance(target, other)
                                || super::panwei::same_instance(target, other)
                                || super::clickhouse::same_instance(target, other)
                                || other
                                    .redis
                                    .as_ref()
                                    .zip(target.redis.as_ref())
                                    .is_some_and(|(a, b)| a.run_id == b.run_id))))
            })
        {
            return Err(unavailable());
        }
        // Public text and MFA each need a dedicated account. Never offer
        // a parallel password-only catalog path for the enrolled principal.
        if let Some(id) = target.authenticator_id()
            && rows.iter().any(|other| {
                other.id != target.id
                    && (other.authenticator_id() == Some(id)
                        || other.session_id == id
                        || other.credential_id == id
                        || other.authenticator_id() == Some(&target.credential_id)
                        || other.authenticator_id() == Some(&target.session_id))
            })
        {
            return Err(unavailable());
        }
        if (matches!(target.scope(), Scope::SftpPublicText | Scope::TunnelHealth)
            || target.authenticator_id().is_some())
            && rows.iter().any(|other| {
                other.id != target.id
                    && (other.session_id == target.session_id
                        || other.credential_id == target.credential_id
                        || (other.host.eq_ignore_ascii_case(&target.host)
                            && other.port == target.port
                            && other.principal.eq_ignore_ascii_case(&target.principal)))
            })
        {
            return Err(unavailable());
        }
        // Only one exact release.txt may be published by this account.
        // Multiple ordinary equality checks keep their former semantics.
        if target.scope() == Scope::SftpRelease
            && (!publications.insert((&target.host, target.port, &target.principal))
                || !release_sessions.insert(&target.session_id))
        {
            return Err(unavailable());
        }
        // One credential can be scoped to multiple tables on the same
        // endpoint, never redirected to a second host, database or role.
        let origin = (
            target.engine,
            &target.mysql,
            &target.hbase,
            target.object.as_ref().map(super::objects::Pin::origin),
            target
                .ssh
                .as_ref()
                .map(|pin| (&pin.host_key_sha256, &pin.root)),
            target.redis.as_ref().map(|pin| {
                (
                    &pin.run_id,
                    &pin.server_version,
                    &pin.root_sha256,
                    pin.database_index,
                )
            }),
            &target.host,
            target.port,
            &target.database,
            &target.principal,
            &target.session_id,
        );
        if accounts
            .insert(&target.credential_id, origin)
            .is_some_and(|previous| previous != origin)
        {
            return Err(unavailable());
        }
    }
    Ok(rows)
}

pub(super) fn for_endpoint(endpoint: &str) -> Result<Vec<Target>> {
    let rows = match endpoint {
        super::COMMAND => configured()?,
        super::REMOTE => super::ssh::configured()?,
        super::STORAGE => super::objects::configured()?,
        _ => return Err(denied()),
    };
    if !rows.iter().all(|t| t.scope().command() == endpoint) {
        return Err(denied());
    }
    Ok(rows)
}

pub(super) fn configured() -> Result<Vec<Target>> {
    #[cfg(test)]
    if let Some(value) = CATALOG.with(|v| v.borrow().clone()) {
        return parse(&value);
    }
    parse(&std::env::var(CONFIG).map_err(|_| unavailable())?)
}

#[cfg(test)]
thread_local! {
    pub(super) static CATALOG:std::cell::RefCell<Option<String>>= const {std::cell::RefCell::new(None)};
}

pub(super) struct Source {
    pub target: Target,
    pub session: SqliteRevision,
    pub secret: VaultRouteRevision,
    pub(super) vault: Weak<Vault>,
    pub(super) needs_reader: bool,
}

impl Source {
    #[cfg(test)]
    pub(super) fn capture(owner: &OrchestrationService, reference: &str) -> Result<Self> {
        Self::capture_for(owner, reference, super::COMMAND)
    }
    pub(super) fn capture_for(
        owner: &OrchestrationService,
        reference: &str,
        endpoint: &str,
    ) -> Result<Self> {
        let target = for_endpoint(endpoint)?
            .into_iter()
            .find(|t| t.digest() == reference)
            .ok_or_else(denied)?;
        let host = owner.live_reads.as_ref().ok_or_else(unavailable)?;
        let vault = host.vault.upgrade().ok_or_else(unavailable)?;
        if !vault
            .status()
            .is_ok_and(|s| matches!(s.state, VaultStateKind::Unlocked))
        {
            return Err(denied());
        }
        let session = SqliteRevision::observe(host.proxy_db.as_deref().ok_or_else(unavailable)?)
            .map_err(|_| unavailable())?;
        session
            .read(|db| target.session(db))
            .map_err(|_| denied())?;
        let secret = vault.observe_route_revision().map_err(|_| denied())?;
        let needs_reader = target.engine == Engine::Hbase
            && !vault
                .has_hbase_reader(&target.digest())
                .map_err(|_| denied())?;
        let source = Self {
            needs_reader,
            target,
            session,
            secret,
            vault: Arc::downgrade(&vault),
        };
        source.check()?;
        Ok(source)
    }

    pub(super) fn check(&self) -> Result<()> {
        if !self.vault.upgrade().is_some_and(|v| {
            v.status()
                .is_ok_and(|s| matches!(s.state, VaultStateKind::Unlocked))
        }) || !for_endpoint(self.target.scope().command())?.contains(&self.target)
        {
            return Err(denied());
        }
        self.session.check_current().map_err(|_| denied())?;
        self.secret.check_current().map_err(|_| denied())?;
        Ok(())
    }

    pub(super) fn credential(&self) -> Result<Zeroizing<String>> {
        self.check()?;
        let vault = self.vault.upgrade().ok_or_else(denied)?;
        if self.target.engine == Engine::Hbase {
            if self.needs_reader {
                return Err(denied());
            }
            let token = vault
                .hbase_reader(&self.target.digest())
                .map_err(|_| denied())?;
            self.check()?;
            return Ok(token);
        }
        let value = vault
            .resolve_for_kind(
                &self.target.reference(),
                match self.target.engine {
                    Engine::Ssh | Engine::Sftp => "ssh-password",
                    Engine::S3 => "s3-secret-key",
                    Engine::Azure => "azure-bearer",
                    Engine::Hbase => return Err(denied()),
                    _ => "db-password",
                },
            )
            .map_err(|_| denied())?
            .filter(|v| !v.is_empty() && v.len() <= 4096 && !v.contains('\0'))
            .ok_or_else(denied)?;
        self.check()?;
        Ok(value)
    }

    // Public classification and a matching hash cannot authorize a
    // reflection of our own login, even if it resembles ordinary text.
    // Run outside store / Vault guards and never return the matching field.
    #[cfg(target_os = "linux")]
    pub(super) fn contains_login(&self, text: &str) -> Result<bool> {
        let target = &self.target;
        if target.scope() != Scope::SftpPublicText {
            return Err(denied());
        }
        let pin = target.ssh.as_ref().ok_or_else(denied)?;
        let secret = self.credential()?;
        let folded = Zeroizing::new(text.to_ascii_lowercase());
        Ok([
            &target.credential_id,
            &target.session_id,
            &target.principal,
            &target.host,
            &pin.host_key_sha256,
            &*secret,
        ]
        .into_iter()
        .any(|part| {
            let value = Zeroizing::new(part.to_ascii_lowercase());
            folded.contains(value.as_str())
        }))
    }

    pub(super) fn while_current<T>(&self, release: impl FnOnce() -> Result<T>) -> Result<T> {
        self.check()?;
        let _vault = self.secret.lock_current().map_err(|_| denied())?;
        let _saved = self.session.lock_current().map_err(|_| denied())?;
        release()
    }
}
