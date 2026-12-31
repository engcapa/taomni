//! Only typed, approved fields can be delivered to a worker. Do not carry a raw
//! database row or a driver response across this boundary.
use super::{Scope, catalog::Target, denied};
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Serialize)]
pub(super) struct Column {
    name: String,
    pub(super) category: &'static str,
    nullable: bool,
}

impl Drop for Column {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.name);
    }
}

pub(super) enum Projection {
    #[cfg(target_os = "linux")]
    PublicProfile([u8; 32]),
    #[cfg(target_os = "linux")]
    PublicProfiles([u8; 32]),
    #[cfg(target_os = "linux")]
    PublicDirectory([u8; 32]),
    Workbook([u8; 32]),
    WorkbookDifferences([u8; 32]),
    #[cfg(target_os = "linux")]
    WorktreeSelection(super::selected_list::Proof),
    ArchiveMembers([u8; 32]),
    WordTable(Vec<crate::viewer::workbook_projection::Cell>),
    #[cfg(target_os = "linux")]
    Chat(super::chat::Answer),
    #[cfg(target_os = "linux")]
    Web(super::web::Snapshot),
    Notes([u8; 32]),
    #[cfg(target_os = "linux")]
    Language(super::workspace::Answer),
    #[cfg(target_os = "linux")]
    Debug(super::workspace::debug::Observation),
    Process {
        recipe: super::workspace::Recipe,
        exit: u8,
    },
    Columns(Vec<Column>),
    Indexes(Vec<super::indexes::Index>),
    ForeignKey(super::foreign_key::Observation),
    RelationStats(super::relation_stats::Observation),
    MariaColumns(super::mariadb::Observation),
    PanweiColumns(super::panwei::Observation),
    ClickhouseColumns(super::clickhouse::Observation),
    StarrocksColumns(super::starrocks::Observation),
    TrinoColumns(super::trino::Observation),
    PrestoColumns(super::presto::Observation),
    SqlserverColumns(super::sqlserver::Observation),
    OracleColumns(super::oracle::Observation),
    HbaseFlags(super::hbase_flags::Observation),
    Keys(Vec<usize>),
    Flag(bool),
    HbaseFlag(super::hbase::Flag),
    Counters(super::redis::Counters),
    HashFlags(super::redis::HashFlags),
    SetMembers(super::redis::SetMembers),
    PublicScores(super::redis::scores::Batch),
    Health(super::tunnel::Health),
    RevisionMatch(bool),
    TreeMatch(super::ssh::tree::Comparison),
    FileMatch(bool),
    #[cfg(target_os = "linux")]
    Release(super::ssh::Release),
    #[cfg(target_os = "linux")]
    PublicText(Box<super::ssh::public_text::Text>),
    ObjectSize(u64),
    ObjectMatch(bool),
    ObjectFields(super::objects::Fields),
    ObjectPaths(super::objects::paths::Values),
    ObjectList(super::objects::Listing),
}
impl Projection {
    pub(super) fn response(&self, t: &Target, id: &str) -> super::Result<Value> {
        let action = t.scope().action();
        match (self, t.scope()) {
            (Self::ForeignKey(fk), Scope::PostgresForeignKey) => fk.response(t, id),
            (Self::RelationStats(values), Scope::PostgresStats) => values.response(t, id),
            (Self::MariaColumns(value), Scope::MariaColumns) => value.response(t, id),
            (Self::PanweiColumns(value), Scope::PanweiColumns) => value.response(t, id),
            (Self::ClickhouseColumns(value), Scope::ClickhouseColumns) => value.response(t, id),
            (Self::StarrocksColumns(value), Scope::StarrocksColumns) => value.response(t, id),
            (Self::TrinoColumns(value), Scope::TrinoColumns) => value.response(t, id),
            (Self::PrestoColumns(value), Scope::PrestoColumns) => value.response(t, id),
            (Self::SqlserverColumns(value), Scope::SqlserverColumns) => value.response(t, id),
            (Self::OracleColumns(value), Scope::OracleColumns) => value.response(t, id),
            (Self::HbaseFlags(value), Scope::HbaseFlags) => value.response(t, id),
            (Self::Indexes(rows), Scope::PostgresIndexes | Scope::MysqlIndexes) => {
                super::indexes::response(rows, t, id)
            }
            (Self::Columns(columns), Scope::PostgresColumns | Scope::MysqlColumns)
                if columns.iter().map(|c| &c.name).eq(t.columns.iter()) =>
            {
                Ok(
                    json!({"operationId":id,"action":action,"schema":t.schema,"table":t.table,"columns":columns}),
                )
            }
            (Self::Keys(indices), Scope::RedisKeys) => {
                let approved = &t.redis.as_ref().ok_or_else(denied)?.keys;
                if indices.len() > approved.len() || indices.windows(2).any(|p| p[0] >= p[1]) {
                    return Err(denied());
                }
                let items = indices
                    .iter()
                    .map(|&i| approved.get(i).ok_or_else(denied))
                    .collect::<super::Result<Vec<_>>>()?;
                Ok(json!({"operationId":id,"action":action,"keys":items}))
            }
            (Self::Health(value), Scope::TunnelHealth) => value.response(t, id),
            (Self::TreeMatch(result), Scope::SshTree) => result.response(t, id),
            (Self::RevisionMatch(same), Scope::SshRevision) => {
                Ok(json!({"operationId":id,"action":action,"matches":same,"exitCode":0}))
            }
            (Self::ObjectSize(bytes), Scope::ObjectSize) if *bytes <= super::objects::MAX_SIZE => {
                Ok(json!({"operationId":id,"action":action,"bytes":bytes}))
            }
            (Self::ObjectList(list), Scope::ObjectList) => {
                let pin = t
                    .object
                    .as_ref()
                    .filter(|pin| pin.valid(t))
                    .ok_or_else(denied)?;
                list.response(pin, id, action)
            }
            (Self::ObjectFields(fields), Scope::ObjectFields) => fields.response(t, id),
            (Self::ObjectPaths(values), Scope::ObjectPaths) => values.response(t, id),
            (Self::ObjectMatch(same), Scope::ObjectVerify) => {
                Ok(json!({"operationId":id,"action":action,"matches":same}))
            }
            #[cfg(target_os = "linux")]
            (Self::Release(value), Scope::SftpRelease) => value.response(t, id),
            #[cfg(target_os = "linux")]
            (Self::PublicText(text), Scope::SftpPublicText) => text.response(t, id),
            (Self::FileMatch(same), Scope::SftpVerify) => {
                Ok(json!({"operationId":id,"action":action,"matches":same}))
            }
            (Self::HashFlags(values), Scope::RedisHashFlags) => values.response(t, id),
            (Self::SetMembers(values), Scope::RedisSetMembers) => values.response(t, id),
            (Self::PublicScores(values), Scope::RedisPublicScores) => values.response(t, id),
            (Self::Counters(values), Scope::RedisCounters) => values.response(t, id),
            (Self::HbaseFlag(value), Scope::HbaseFlag) => value.response(t, id),
            (Self::Flag(value), Scope::RedisFlag) => {
                let [key] = t.redis.as_ref().ok_or_else(denied)?.keys.as_slice() else {
                    return Err(denied());
                };
                Ok(json!({"operationId":id,"action":action,"key":key,"value":value}))
            }
            _ => Err(denied()),
        }
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(super) enum Failure {
    Failed,
    Permissions,
    Route,
    Cancelled,
    Revoked,
    Unconfirmed,
}
use Failure::*;
type Result<T> = std::result::Result<T, Failure>;

impl Column {
    pub(super) fn checked(
        expected: &str,
        name: String,
        category: &'static str,
        nullable: bool,
    ) -> Result<Self> {
        if expected != name || !super::catalog::identifier(expected) {
            return Err(Failed);
        }
        Ok(Self {
            name,
            category,
            nullable,
        })
    }
}
