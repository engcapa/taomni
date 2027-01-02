//! Couple the plan, destination, protocol and persisted receipt. Two
//! different projections on one engine still require separate approvals.
use super::{Failure, Projection, Review};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Engine {
    Postgresql,
    Mysql,
    Mariadb,
    Panweidb,
    Clickhouse,
    Starrocks,
    Trino,
    Presto,
    Sqlserver,
    Oracle,
    Redis,
    Hbase,
    Ssh,
    Sftp,
    S3,
    Azure,
}

impl Engine {
    pub(super) fn storage(self) -> bool {
        matches!(self, Self::S3 | Self::Azure)
    }
    pub(super) fn remote(self) -> bool {
        matches!(self, Self::Ssh | Self::Sftp)
    }
    pub(super) fn session_type(self) -> &'static str {
        match self {
            Self::Postgresql => "PostgreSQL",
            Self::Mysql => "MySQL",
            // The desktop importer persists MariaDB as a MySQL-wire endpoint.
            // Only a separate registration and MariaDB probe qualify it.
            Self::Mariadb => "MySQL",
            Self::Panweidb => "PanWeiDB",
            Self::Clickhouse => "ClickHouse",
            Self::Starrocks => "StarRocks",
            Self::Trino | Self::Presto => "Presto",
            Self::Sqlserver => "SQLServer",
            Self::Oracle => "Oracle",
            Self::Redis => "Redis",
            Self::Hbase => "HBaseShell",
            Self::Ssh => "SSH",
            Self::Sftp => "SFTP",
            Self::S3 => "S3",
            Self::Azure => "AzureBlob",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Scope {
    PostgresColumns,
    PostgresIndexes,
    PostgresForeignKey,
    PostgresStats,
    MysqlColumns,
    MariaColumns,
    PanweiColumns,
    ClickhouseColumns,
    StarrocksColumns,
    TrinoColumns,
    PrestoColumns,
    SqlserverColumns,
    OracleColumns,
    MysqlIndexes,
    RedisKeys,
    RedisFlag,
    RedisCounters,
    RedisHashFlags,
    RedisSetMembers,
    RedisPublicScores,
    HbaseFlag,
    HbaseFlags,
    SshRevision,
    SshTree,
    TunnelHealth,
    SftpVerify,
    SftpRelease,
    SftpPublicText,
    Workbook,
    WorkbookDifferences,
    WordTable,
    ArchiveMembers,
    SelectedList,
    IncludeGraph,
    PublicProfile,
    PublicProfiles,
    PublicDirectory,
    NoteRead,
    NoteSearch,
    Chat,
    Web,
    Link,
    ObjectSize,
    ObjectVerify,
    ObjectFields,
    ObjectPaths,
    ObjectList,
    Build,
    Test,
    ProjectBuild,
    ProjectTest,
    Definition,
    References,
    Rename,
    Debug,
}

impl Scope {
    // These older SSH and SFTP operations use the original desktop
    // confirmation and its exact audit row. They do not borrow the separate
    // one-time grant for a tree or a tunnel.
    pub(super) fn remote_comparison(self) -> bool {
        matches!(
            self,
            Self::SshRevision | Self::SftpVerify | Self::SftpPublicText | Self::SftpRelease
        )
    }
    // These four actions require the desktop confirmation and its exact
    // receipt. ObjectPaths must also present its separate path grant.
    pub(super) fn storage_inspection(self) -> bool {
        matches!(
            self,
            Self::ObjectSize | Self::ObjectVerify | Self::ObjectList | Self::ObjectFields
        )
    }

    // These two original single-table actions use the desktop confirmation
    // itself. Unlike foreign keys or planner statistics, they have no
    // separate selection grant to create, transfer, or replay.
    pub(super) fn simple_postgres_catalog(self) -> bool {
        matches!(self, Self::PostgresColumns | Self::PostgresIndexes)
    }

    pub(super) fn postgres_catalog(self) -> bool {
        self.simple_postgres_catalog()
            || matches!(self, Self::PostgresForeignKey | Self::PostgresStats)
    }

    pub(super) fn bound_selection(self) -> bool {
        self.reviewed_redis()
            || matches!(
                self,
                Self::PostgresForeignKey
                    | Self::PostgresStats
                    | Self::MariaColumns
                    | Self::PanweiColumns
                    | Self::ClickhouseColumns
                    | Self::StarrocksColumns
                    | Self::TrinoColumns
                    | Self::PrestoColumns
                    | Self::SqlserverColumns
                    | Self::OracleColumns
                    | Self::HbaseFlags
                    | Self::ObjectPaths
                    | Self::SshTree
            )
    }
    pub(super) fn reviewed_redis(self) -> bool {
        matches!(
            self,
            Self::RedisHashFlags | Self::RedisSetMembers | Self::RedisPublicScores
        )
    }
    pub(super) fn notes(self) -> bool {
        matches!(self, Self::NoteRead | Self::NoteSearch)
    }
    pub(super) fn language(self) -> bool {
        matches!(self, Self::Definition | Self::References | Self::Rename)
    }
    pub(super) fn worktree_selection(self) -> bool {
        matches!(self, Self::SelectedList | Self::IncludeGraph)
    }

    pub(super) fn requires_bound_cancel(self) -> bool {
        self.worktree_selection()
            || matches!(
                self,
                Self::PublicProfile
                    | Self::PublicProfiles
                    | Self::PublicDirectory
                    | Self::TunnelHealth
                    | Self::WorkbookDifferences
                    | Self::WordTable
                    | Self::ArchiveMembers
                    | Self::Debug
            )
    }
    pub(super) fn workspace(self) -> bool {
        self.language()
            || matches!(
                self,
                Self::Build
                    | Self::Test
                    | Self::ProjectBuild
                    | Self::ProjectTest
                    | Self::Debug
                    | Self::SelectedList
                    | Self::IncludeGraph
            )
    }
    pub(super) fn command(self) -> &'static str {
        if matches!(
            self,
            Self::Web
                | Self::Link
                | Self::PublicProfile
                | Self::PublicProfiles
                | Self::PublicDirectory
        ) {
            super::WEB
        } else if self == Self::Chat {
            super::LOCAL_CHAT
        } else if matches!(
            self,
            Self::Workbook | Self::WorkbookDifferences | Self::WordTable | Self::ArchiveMembers
        ) {
            super::WORKBOOK
        } else if self.notes() {
            super::NOTES
        } else if self.workspace() {
            super::workspace::COMMAND
        } else if matches!(
            self,
            Self::SshRevision
                | Self::SshTree
                | Self::TunnelHealth
                | Self::SftpVerify
                | Self::SftpRelease
                | Self::SftpPublicText
        ) {
            super::REMOTE
        } else if self.storage_inspection() || self == Self::ObjectPaths {
            super::STORAGE
        } else {
            super::COMMAND
        }
    }
    pub(super) fn from_action(action: &str) -> Option<Self> {
        match action {
            super::CHAT => Some(Self::Chat),
            super::SNAPSHOT => Some(Self::Web),
            super::FOLLOW => Some(Self::Link),
            super::PUBLIC_PROFILE => Some(Self::PublicProfile),
            super::PUBLIC_PROFILES => Some(Self::PublicProfiles),
            super::PUBLIC_DIRECTORY => Some(Self::PublicDirectory),
            super::CELLS => Some(Self::Workbook),
            super::WORD_TABLE => Some(Self::WordTable),
            super::ARCHIVE_MEMBERS => Some(Self::ArchiveMembers),
            super::SELECTED_LIST => Some(Self::SelectedList),
            super::INCLUDE_GRAPH => Some(Self::IncludeGraph),
            super::CELL_DIFFERENCES => Some(Self::WorkbookDifferences),
            super::NOTE_READ => Some(Self::NoteRead),
            super::NOTE_SEARCH => Some(Self::NoteSearch),
            super::workspace::BUILD => Some(Self::Build),
            super::workspace::PROJECT_BUILD => Some(Self::ProjectBuild),
            super::workspace::PROJECT_TEST => Some(Self::ProjectTest),
            super::workspace::TEST => Some(Self::Test),
            super::workspace::DEFINITION => Some(Self::Definition),
            super::workspace::REFERENCES => Some(Self::References),
            super::workspace::RENAME => Some(Self::Rename),
            super::workspace::DEBUG => Some(Self::Debug),

            super::OBJECT_SIZE => Some(Self::ObjectSize),
            super::OBJECT_LIST => Some(Self::ObjectList),
            super::OBJECT_VERIFY => Some(Self::ObjectVerify),
            super::OBJECT_FIELDS => Some(Self::ObjectFields),
            super::OBJECT_PATHS => Some(Self::ObjectPaths),
            super::ACTION => Some(Self::PostgresColumns),
            super::PG_FOREIGN_KEY => Some(Self::PostgresForeignKey),
            super::PG_STATS => Some(Self::PostgresStats),
            super::PG_INDEXES => Some(Self::PostgresIndexes),
            super::MYSQL => Some(Self::MysqlColumns),
            super::MARIADB => Some(Self::MariaColumns),
            super::PANWEI => Some(Self::PanweiColumns),
            super::CLICKHOUSE => Some(Self::ClickhouseColumns),
            super::STARROCKS => Some(Self::StarrocksColumns),
            super::TRINO => Some(Self::TrinoColumns),
            super::PRESTO => Some(Self::PrestoColumns),
            super::SQLSERVER => Some(Self::SqlserverColumns),
            super::ORACLE => Some(Self::OracleColumns),
            super::MYSQL_INDEXES => Some(Self::MysqlIndexes),
            super::TUNNEL_HEALTH => Some(Self::TunnelHealth),
            super::REVISION => Some(Self::SshRevision),
            super::SSH_TREE => Some(Self::SshTree),
            super::SFTP_RELEASE => Some(Self::SftpRelease),
            super::SFTP_TEXT => Some(Self::SftpPublicText),
            super::SFTP_VERIFY => Some(Self::SftpVerify),
            super::REDIS_KEYS => Some(Self::RedisKeys),
            super::REDIS_GET => Some(Self::RedisFlag),
            super::REDIS_COUNTERS => Some(Self::RedisCounters),
            super::REDIS_HASH_FLAGS => Some(Self::RedisHashFlags),
            super::REDIS_SET_MEMBERS => Some(Self::RedisSetMembers),
            super::REDIS_PUBLIC_SCORES => Some(Self::RedisPublicScores),
            super::HBASE_GET => Some(Self::HbaseFlag),
            super::HBASE_FLAGS => Some(Self::HbaseFlags),
            _ => None,
        }
    }
    pub(super) fn action(self) -> &'static str {
        match self {
            Self::ObjectSize => super::OBJECT_SIZE,
            Self::ObjectList => super::OBJECT_LIST,
            Self::ObjectVerify => super::OBJECT_VERIFY,
            Self::ObjectFields => super::OBJECT_FIELDS,
            Self::ObjectPaths => super::OBJECT_PATHS,
            Self::Chat => super::CHAT,
            Self::Web => super::SNAPSHOT,
            Self::Link => super::FOLLOW,
            Self::PublicProfile => super::PUBLIC_PROFILE,
            Self::PublicProfiles => super::PUBLIC_PROFILES,
            Self::PublicDirectory => super::PUBLIC_DIRECTORY,
            Self::Workbook => super::CELLS,
            Self::WordTable => super::WORD_TABLE,
            Self::ArchiveMembers => super::ARCHIVE_MEMBERS,
            Self::SelectedList => super::SELECTED_LIST,
            Self::IncludeGraph => super::INCLUDE_GRAPH,
            Self::WorkbookDifferences => super::CELL_DIFFERENCES,
            Self::NoteRead => super::NOTE_READ,
            Self::NoteSearch => super::NOTE_SEARCH,
            Self::Build => super::workspace::BUILD,
            Self::ProjectBuild => super::workspace::PROJECT_BUILD,
            Self::ProjectTest => super::workspace::PROJECT_TEST,
            Self::Test => super::workspace::TEST,
            Self::Definition => super::workspace::DEFINITION,
            Self::References => super::workspace::REFERENCES,
            Self::Rename => super::workspace::RENAME,
            Self::Debug => super::workspace::DEBUG,

            Self::PostgresColumns => super::ACTION,
            Self::PostgresIndexes => super::PG_INDEXES,
            Self::PostgresForeignKey => super::PG_FOREIGN_KEY,
            Self::PostgresStats => super::PG_STATS,
            Self::MysqlColumns => super::MYSQL,
            Self::MariaColumns => super::MARIADB,
            Self::PanweiColumns => super::PANWEI,
            Self::ClickhouseColumns => super::CLICKHOUSE,
            Self::StarrocksColumns => super::STARROCKS,
            Self::TrinoColumns => super::TRINO,
            Self::PrestoColumns => super::PRESTO,
            Self::SqlserverColumns => super::SQLSERVER,
            Self::OracleColumns => super::ORACLE,
            Self::MysqlIndexes => super::MYSQL_INDEXES,
            Self::RedisKeys => super::REDIS_KEYS,
            Self::SshRevision => super::REVISION,
            Self::SshTree => super::SSH_TREE,
            Self::TunnelHealth => super::TUNNEL_HEALTH,
            Self::SftpVerify => super::SFTP_VERIFY,
            Self::SftpRelease => super::SFTP_RELEASE,
            Self::SftpPublicText => super::SFTP_TEXT,
            Self::RedisFlag => super::REDIS_GET,
            Self::RedisCounters => super::REDIS_COUNTERS,
            Self::RedisHashFlags => super::REDIS_HASH_FLAGS,
            Self::RedisSetMembers => super::REDIS_SET_MEMBERS,
            Self::RedisPublicScores => super::REDIS_PUBLIC_SCORES,
            Self::HbaseFlag => super::HBASE_GET,
            Self::HbaseFlags => super::HBASE_FLAGS,
        }
    }
    pub(super) fn destination(self) -> &'static str {
        match self {
            Self::Chat => "local:model",
            Self::Debug => "local:debug-step",
            Self::Web | Self::Link => "browser:sandbox",
            Self::PublicProfile => "local:public-session-name",
            Self::PublicProfiles => "local:public-session-names",
            Self::PublicDirectory => "local:public-session-directory",
            Self::Workbook => "local:public-workbook",
            Self::WordTable => "local:public-word-table",
            Self::ArchiveMembers => "local:public-archive",
            Self::SelectedList => "local:selected-directory",
            Self::IncludeGraph => "local:include-graph",
            Self::WorkbookDifferences => "local:public-workbook-differences",
            Self::NoteRead | Self::NoteSearch => "local:notes",
            Self::Build | Self::Test | Self::ProjectBuild | Self::ProjectTest => "local:execution",
            Self::Definition | Self::References | Self::Rename => "local:language",
            Self::PostgresColumns
            | Self::PostgresIndexes
            | Self::PostgresForeignKey
            | Self::PostgresStats => "session:postgresql",
            Self::MysqlColumns | Self::MysqlIndexes => "session:mysql",
            Self::MariaColumns => "session:mariadb",
            Self::PanweiColumns => "session:panweidb",
            Self::ClickhouseColumns => "session:clickhouse",
            Self::StarrocksColumns => "session:starrocks",
            Self::TrinoColumns => "session:trino",
            Self::PrestoColumns => "session:presto",
            Self::SqlserverColumns => "session:sqlserver",
            Self::OracleColumns => "session:oracle",
            Self::RedisKeys
            | Self::RedisFlag
            | Self::RedisCounters
            | Self::RedisHashFlags
            | Self::RedisSetMembers
            | Self::RedisPublicScores => "session:redis",
            Self::HbaseFlag => "session:hbase",
            Self::HbaseFlags => "session:hbase-flags",
            Self::ObjectPaths => "session:object-paths",
            Self::SshRevision => "session:ssh",
            Self::SshTree => "session:ssh-tree",
            Self::TunnelHealth => "session:ssh-ready",
            Self::SftpVerify => "session:sftp",
            Self::SftpRelease => "session:sftp-release",
            Self::SftpPublicText => "session:sftp-public-text",
            Self::ObjectSize | Self::ObjectVerify | Self::ObjectList | Self::ObjectFields => {
                "session:object"
            }
        }
    }
    pub(super) fn policy(self) -> &'static str {
        match self {
            Self::ObjectSize => "worker.session.object.size.v1",
            Self::ObjectList => "worker.session.object.list.v1",
            Self::ObjectVerify => "worker.session.object.verify.v1",
            Self::ObjectFields => "worker.session.object.fields.v1",
            Self::ObjectPaths => "worker.session.object.paths.v1",
            Self::Chat => "worker.local.chat.v1",
            Self::Web => "worker.browser.document.v1",
            Self::Link => "worker.browser.link.v1",
            Self::PublicProfile => "worker.session.public-profile.v1",
            Self::PublicProfiles => "worker.session.public-profiles.v1",
            Self::PublicDirectory => "worker.session.public-directory.v1",
            Self::Workbook => "worker.workbook.cells.v1",
            Self::WordTable => "worker.word-table.cells.v1",
            Self::ArchiveMembers => "worker.archive.members.v1",
            Self::SelectedList => "worker.directory.selected.v1",
            Self::IncludeGraph => "worker.workspace.include-graph.v1",
            Self::WorkbookDifferences => "worker.workbook.differences.v1",
            Self::NoteRead => "worker.notes.read.v1",
            Self::NoteSearch => "worker.notes.search.v1",
            Self::Build => "worker.workspace.build.v1",
            Self::Test => "worker.workspace.test.v1",
            Self::ProjectBuild => "worker.workspace.project.build.v1",
            Self::ProjectTest => "worker.workspace.project.test.v1",
            Self::Definition => "worker.language.definition.v1",
            Self::References => "worker.language.references.v1",
            Self::Rename => "worker.language.rename.v1",
            Self::Debug => "worker.debug.c-step.v1",

            Self::PostgresColumns => "worker.session.postgres.v1",
            Self::PostgresIndexes => "worker.session.postgres.indexes.v1",
            Self::PostgresForeignKey => "worker.session.postgres.foreign-key.v1",
            Self::PostgresStats => "worker.session.postgres.relation-stats.v1",
            Self::MysqlColumns => "worker.session.mysql.v1",
            Self::MariaColumns => "worker.session.mariadb.columns.v1",
            Self::PanweiColumns => "worker.session.panweidb.columns.v1",
            Self::ClickhouseColumns => "worker.session.clickhouse.columns.v1",
            Self::StarrocksColumns => "worker.session.starrocks.columns.v1",
            Self::TrinoColumns => "worker.session.trino.columns.v1",
            Self::PrestoColumns => "worker.session.presto.columns.v1",
            Self::SqlserverColumns => "worker.session.sqlserver.columns.v1",
            Self::OracleColumns => "worker.session.oracle.columns.v1",
            Self::MysqlIndexes => "worker.session.mysql.indexes.v1",
            Self::RedisKeys => "worker.session.redis.keys.v1",
            Self::RedisFlag => "worker.session.redis.flag.v1",
            Self::RedisCounters => "worker.session.redis.counters.v1",
            Self::RedisHashFlags => "worker.session.redis.hash-flags.v1",
            Self::RedisSetMembers => "worker.session.redis.set-members.v1",
            Self::RedisPublicScores => "worker.session.redis.public-scores.v1",
            Self::HbaseFlag => "worker.session.hbase.flag.v1",
            Self::HbaseFlags => "worker.session.hbase.flags.v1",
            Self::SshRevision => "worker.session.ssh.revision.v1",
            Self::SshTree => "worker.session.ssh.tree.v1",
            Self::TunnelHealth => "worker.session.ssh.tunnel.health.v1",
            Self::SftpVerify => "worker.session.sftp.verify.v1",
            Self::SftpRelease => "worker.session.sftp.release.v1",
            Self::SftpPublicText => "worker.session.sftp.public-text.v1",
        }
    }
}

pub(super) async fn read(
    review: Arc<Review>,
    stop: CancellationToken,
) -> std::result::Result<Projection, Failure> {
    if review.access.scope != review.resource.scope() {
        return Err(Failure::Revoked);
    }
    match review.access.scope {
        #[cfg(target_os = "linux")]
        Scope::Chat => super::chat::run(review, stop).await,
        #[cfg(target_os = "linux")]
        Scope::SelectedList | Scope::IncludeGraph => super::selected_list::read(review, stop).await,
        #[cfg(not(target_os = "linux"))]
        Scope::SelectedList | Scope::IncludeGraph => Err(Failure::Revoked),
        #[cfg(target_os = "linux")]
        Scope::Debug => super::workspace::debug::run(review, stop).await,
        #[cfg(not(target_os = "linux"))]
        Scope::Debug => Err(Failure::Revoked),
        #[cfg(not(target_os = "linux"))]
        Scope::Chat
        | Scope::Web
        | Scope::Link
        | Scope::PublicProfile
        | Scope::PublicProfiles
        | Scope::PublicDirectory => Err(Failure::Revoked),
        #[cfg(target_os = "linux")]
        Scope::PublicProfile | Scope::PublicProfiles | Scope::PublicDirectory => {
            super::dev_profiles::disclosure::read(review, stop).await
        }
        #[cfg(target_os = "linux")]
        Scope::Web | Scope::Link => super::web::run(review, stop).await,
        #[cfg(target_os = "linux")]
        Scope::ObjectSize
        | Scope::ObjectVerify
        | Scope::ObjectList
        | Scope::ObjectFields
        | Scope::ObjectPaths => super::objects::read(review, stop).await,
        #[cfg(not(target_os = "linux"))]
        Scope::ObjectSize
        | Scope::ObjectVerify
        | Scope::ObjectList
        | Scope::ObjectFields
        | Scope::ObjectPaths => Err(Failure::Revoked),
        #[cfg(target_os = "linux")]
        Scope::HbaseFlag => super::hbase::read(review, stop).await,
        #[cfg(not(target_os = "linux"))]
        Scope::HbaseFlag => Err(Failure::Revoked),
        #[cfg(target_os = "linux")]
        Scope::HbaseFlags => super::hbase_flags::read(review, stop).await,
        #[cfg(not(target_os = "linux"))]
        Scope::HbaseFlags => Err(Failure::Revoked),
        #[cfg(target_os = "linux")]
        Scope::SftpRelease | Scope::SftpPublicText => super::ssh::read(review, stop).await,
        #[cfg(not(target_os = "linux"))]
        Scope::SftpRelease | Scope::SftpPublicText => Err(Failure::Revoked),
        Scope::TunnelHealth | Scope::SshRevision | Scope::SshTree | Scope::SftpVerify => {
            super::ssh::read(review, stop).await
        }
        Scope::Workbook | Scope::WorkbookDifferences | Scope::WordTable | Scope::ArchiveMembers => {
            super::workbook::read(review, stop).await
        }
        Scope::NoteRead | Scope::NoteSearch => super::notes::read(review, stop).await,
        Scope::Build
        | Scope::Test
        | Scope::ProjectBuild
        | Scope::ProjectTest
        | Scope::Definition
        | Scope::References
        | Scope::Rename => super::workspace::run(review, stop).await,
        Scope::PostgresColumns
        | Scope::PostgresIndexes
        | Scope::PostgresForeignKey
        | Scope::PostgresStats => super::postgres::read(review, stop).await,
        #[cfg(target_os = "linux")]
        Scope::MysqlColumns | Scope::MysqlIndexes => super::mysql::read(review, stop).await,
        #[cfg(not(target_os = "linux"))]
        Scope::MysqlColumns | Scope::MysqlIndexes => Err(Failure::Revoked),
        #[cfg(target_os = "linux")]
        Scope::MariaColumns => super::mysql::read_mariadb(review, stop).await,
        #[cfg(not(target_os = "linux"))]
        Scope::MariaColumns => Err(Failure::Revoked),
        #[cfg(target_os = "linux")]
        Scope::PanweiColumns => super::panwei::read(review, stop).await,
        #[cfg(not(target_os = "linux"))]
        Scope::PanweiColumns => Err(Failure::Revoked),
        #[cfg(target_os = "linux")]
        Scope::ClickhouseColumns => super::clickhouse::read(review, stop).await,
        #[cfg(not(target_os = "linux"))]
        Scope::ClickhouseColumns => Err(Failure::Revoked),
        #[cfg(target_os = "linux")]
        Scope::StarrocksColumns => super::starrocks::read(review, stop).await,
        #[cfg(not(target_os = "linux"))]
        Scope::StarrocksColumns => Err(Failure::Revoked),
        #[cfg(target_os = "linux")]
        Scope::TrinoColumns => super::trino::read(review, stop).await,
        #[cfg(not(target_os = "linux"))]
        Scope::TrinoColumns => Err(Failure::Revoked),
        #[cfg(target_os = "linux")]
        Scope::PrestoColumns => super::presto::read(review, stop).await,
        #[cfg(not(target_os = "linux"))]
        Scope::PrestoColumns => Err(Failure::Revoked),
        #[cfg(target_os = "linux")]
        Scope::SqlserverColumns => super::sqlserver::read(review, stop).await,
        #[cfg(not(target_os = "linux"))]
        Scope::SqlserverColumns => Err(Failure::Revoked),
        #[cfg(target_os = "linux")]
        Scope::OracleColumns => super::oracle::read(review, stop).await,
        #[cfg(not(target_os = "linux"))]
        Scope::OracleColumns => Err(Failure::Revoked),
        #[cfg(target_os = "linux")]
        Scope::RedisHashFlags | Scope::RedisSetMembers | Scope::RedisPublicScores => {
            super::redis::read(review, stop).await
        }
        #[cfg(not(target_os = "linux"))]
        Scope::RedisHashFlags | Scope::RedisSetMembers | Scope::RedisPublicScores => {
            Err(Failure::Revoked)
        }
        Scope::RedisKeys | Scope::RedisFlag | Scope::RedisCounters => {
            super::redis::read(review, stop).await
        }
    }
}
