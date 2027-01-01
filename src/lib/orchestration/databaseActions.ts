// Public operation metadata, capability filtering and plan eligibility.
// Transport and acquisition remain in databaseSession and each selection policy.
export const databaseAction = "db.postgres.describe";

export const pgStatsAction = "db.postgres.relation_stats";
export const pgForeignKeyAction = "db.postgres.foreign_key";
export const pgIndexesAction = "db.postgres.indexes";
export const mysqlIndexesAction = "db.mysql.indexes";
export const mariaAction = "db.mariadb.describe";
export const panweiAction = "db.panweidb.describe";
export const clickhouseAction = "db.clickhouse.describe";
export const starrocksAction = "db.starrocks.describe";
export const trinoAction = "db.trino.describe";
export const prestoAction = "db.presto.describe";
export const sqlserverAction = "db.sqlserver.describe";
export const oracleAction = "db.oracle.describe";
export const mysqlAction = "db.mysql.describe";
export const hbaseAction = "hbase.get";
export const hbaseFlagsAction = "hbase.get_flags";
export const redisKeysAction = "redis.list_keys";
export const redisFlagAction = "redis.get";
export const redisCountersAction = "redis.get_counters";
export const redisHashAction = "redis.get_hash_flags";
export const redisSetAction = "redis.check_set_members";
export const redisScoresAction = "redis.read_public_scores";
export const healthAction = "tunnel.read_health";
export const sshTreeAction = "ssh.verify_tree";
export const sshRevisionAction = "terminal.run";
export const sftpTextAction = "sftp.read_public_text";
export const sftpReleaseAction = "sftp.read_release";
export const sftpVerifyAction = "sftp.verify_file";
export const objectListAction = "storage.list_prefix";
export const objectSizeAction = "storage.object_size";
export const objectPathsAction = "storage.read_paths";
export const objectFieldsAction = "storage.read_fields";
export const objectVerifyAction = "storage.verify_object";
export const databaseOptions = {
  [objectListAction]: {
    setting: "objectList", capability: "storage.list", id: "object-list", plan: "orchestration.objectListPlan",
    approve: "orchestration.objectListApprove", title: "orchestration.objectListTitle",
  },
  [objectSizeAction]: {
    setting: "objectSize", capability: "storage.size", id: "object-size", plan: "orchestration.objectSizePlan",
    approve: "orchestration.objectSizeApprove", title: "orchestration.objectSizeTitle",
  },
  [objectFieldsAction]: {
    setting: "objectFields", capability: "storage.fields", id: "object-fields", plan: "orchestration.objectFieldsPlan",
    approve: "orchestration.objectFieldsApprove", title: "orchestration.objectFieldsTitle",
  },
  [objectPathsAction]: {
    setting: "objectPaths", capability: "storage.paths", id: "object-paths", plan: "orchestration.objectPathsPlan",
    approve: "orchestration.objectPathsApprove", title: "orchestration.objectPathsTitle",
  },
  [objectVerifyAction]: {
    setting: "objectVerify", capability: "storage.verify", id: "object-verify", plan: "orchestration.objectVerifyPlan",
    approve: "orchestration.objectVerifyApprove", title: "orchestration.objectVerifyTitle",
  },
  [healthAction]: {
    setting: "sshHealth", capability: "ssh.health", id: "ssh-health", plan: "orchestration.healthPlan",
    approve: "orchestration.healthApprove", title: "orchestration.healthTitle",
  },
  [sshTreeAction]: {
    setting: "sshTree", capability: "ssh.tree", id: "ssh-tree", plan: "orchestration.sshTreePlan",
    approve: "orchestration.sshTreeApprove", title: "orchestration.sshTreeTitle",
  },
  [sshRevisionAction]: {
    setting: "sshRevision", capability: "ssh.revision", id: "ssh-revision", plan: "orchestration.sshRevisionPlan",
    approve: "orchestration.sshRevisionApprove", title: "orchestration.sshRevisionTitle",
  },
  [sftpTextAction]: {
    setting: "sftpText", capability: "sftp.publicText", id: "sftp-text", plan: "orchestration.sftpTextPlan",
    approve: "orchestration.sftpTextApprove", title: "orchestration.sftpTextTitle",
  },
  [sftpReleaseAction]: {
    setting: "sftpRelease", capability: "sftp.release", id: "sftp-release", plan: "orchestration.sftpReleasePlan",
    approve: "orchestration.sftpReleaseApprove", title: "orchestration.sftpReleaseTitle",
  },
  [sftpVerifyAction]: {
    setting: "sftpVerify", capability: "sftp.verify", id: "sftp-verify", plan: "orchestration.sftpVerifyPlan",
    approve: "orchestration.sftpVerifyApprove", title: "orchestration.sftpVerifyTitle",
  },
  [databaseAction]: {
    setting: "postgresMetadata", capability: "db.postgres", id: "postgres",
    plan: "orchestration.dbPlan", approve: "orchestration.dbPlanApprove", title: "orchestration.dbTitle",
  },
  [pgStatsAction]: {
    setting: "postgresStats", capability: pgStatsAction, id: "postgres-stats",
    plan: "orchestration.pgStatsPlan", approve: "orchestration.pgStatsApprove", title: "orchestration.pgStatsTitle",
  },
  [pgForeignKeyAction]: {
    setting: "postgresForeignKey", capability: pgForeignKeyAction, id: "postgres-foreign-key",
    plan: "orchestration.pgForeignKeyPlan", approve: "orchestration.pgForeignKeyApprove", title: "orchestration.pgForeignKeyTitle",
  },
  [pgIndexesAction]: {
    setting: "postgresIndexes", capability: "db.postgres.indexes", id: "postgres-indexes",
    plan: "orchestration.pgIndexesPlan", approve: "orchestration.pgIndexesApprove", title: "orchestration.pgIndexesTitle",
  },
  [panweiAction]: {
    setting: "panweiMetadata", capability: panweiAction, id: "panweidb",
    plan: "orchestration.panweiPlan", approve: "orchestration.panweiApprove", title: "orchestration.panweiTitle",
  },
  [clickhouseAction]: {
    setting: "clickhouseMetadata", capability: clickhouseAction, id: "clickhouse",
    plan: "orchestration.clickhousePlan", approve: "orchestration.clickhouseApprove", title: "orchestration.clickhouseTitle",
  },
  [starrocksAction]: {
    setting: "starrocksMetadata", capability: starrocksAction, id: "starrocks",
    plan: "orchestration.starrocksPlan", approve: "orchestration.starrocksApprove", title: "orchestration.starrocksTitle",
  },
  [trinoAction]: {
    setting: "trinoMetadata", capability: trinoAction, id: "trino",
    plan: "orchestration.trinoPlan", approve: "orchestration.trinoApprove", title: "orchestration.trinoTitle",
  },
  [prestoAction]: {
    setting: "prestoMetadata", capability: prestoAction, id: "presto",
    plan: "orchestration.prestoPlan", approve: "orchestration.prestoApprove", title: "orchestration.prestoTitle",
  },
  [sqlserverAction]: {
    setting: "sqlserverMetadata", capability: sqlserverAction, id: "sqlserver",
    plan: "orchestration.sqlserverPlan", approve: "orchestration.sqlserverApprove", title: "orchestration.sqlserverTitle",
  },
  [oracleAction]: {
    setting: "oracleMetadata", capability: oracleAction, id: "oracle",
    plan: "orchestration.oraclePlan", approve: "orchestration.oracleApprove", title: "orchestration.oracleTitle",
  },
  [mariaAction]: {
    setting: "mariadbMetadata", capability: mariaAction, id: "mariadb",
    plan: "orchestration.mariaPlan", approve: "orchestration.mariaApprove", title: "orchestration.mariaTitle",
  },
  [mysqlAction]: {
    setting: "mysqlMetadata", capability: "db.mysql", id: "mysql",
    plan: "orchestration.mysqlPlan", approve: "orchestration.mysqlPlanApprove", title: "orchestration.mysqlTitle",
  },
  [mysqlIndexesAction]: {
    setting: "mysqlIndexes", capability: "db.mysql.indexes", id: "mysql-indexes",
    plan: "orchestration.mysqlIndexesPlan", approve: "orchestration.mysqlIndexesApprove", title: "orchestration.mysqlIndexesTitle",
  },
  [hbaseAction]: {
    setting: "hbaseFlag", capability: "hbase.flag", id: "hbase-flag",
    plan: "orchestration.hbasePlan", approve: "orchestration.hbaseApprove", title: "orchestration.hbaseTitle",
  },
  [hbaseFlagsAction]: {
    setting: "hbaseFlags", capability: hbaseFlagsAction, id: "hbase-flags",
    plan: "orchestration.hbaseFlagsPlan", approve: "orchestration.hbaseFlagsApprove", title: "orchestration.hbaseFlagsTitle",
  },
  [redisKeysAction]: {
    setting: "redisKeys", capability: "redis.keys", id: "redis-keys",
    plan: "orchestration.redisKeysPlan", approve: "orchestration.redisKeysApprove", title: "orchestration.redisKeysTitle",
  },
  [redisSetAction]: {
    setting: "redisSetMembers", capability: "redis.setMembers", id: "redis-set-members",
    plan: "orchestration.redisSetPlan", approve: "orchestration.redisSetApprove", title: "orchestration.redisSetTitle",
  },
  [redisScoresAction]: {
    setting: "redisPublicScores", capability: "redis.publicScores", id: "redis-public-scores",
    plan: "orchestration.redisScoresPlan", approve: "orchestration.redisScoresApprove", title: "orchestration.redisScoresTitle",
  },
  [redisHashAction]: {
    setting: "redisHashFlags", capability: "redis.hashFlags", id: "redis-hash-flags",
    plan: "orchestration.redisHashPlan", approve: "orchestration.redisHashApprove", title: "orchestration.redisHashTitle",
  },
  [redisCountersAction]: {
    setting: "redisCounters", capability: "redis.counters", id: "redis-counters",
    plan: "orchestration.redisCountersPlan", approve: "orchestration.redisCountersApprove", title: "orchestration.redisCountersTitle",
  },
  [redisFlagAction]: {
    setting: "redisFlag", capability: "redis.flag", id: "redis-flag",
    plan: "orchestration.redisFlagPlan", approve: "orchestration.redisFlagApprove", title: "orchestration.redisFlagTitle",
  },
} as const;
export type DatabaseAction = keyof typeof databaseOptions;
export const databaseActions = Object.keys(databaseOptions) as DatabaseAction[];
export const objectAction = (v: string | undefined) => v === objectListAction || v === objectSizeAction || v === objectVerifyAction || v === objectFieldsAction || v === objectPathsAction;
export const remoteAction = (v: string | undefined) => v === healthAction || v === sshTreeAction || v === sshRevisionAction || v === sftpVerifyAction || v === sftpReleaseAction || v === sftpTextAction;
// Shared owner checks do not merge the SSH and object storage IPC endpoints.
export const remoteSessionAction = (v: string | undefined) => remoteAction(v) || objectAction(v);
export const redisAction = (v: DatabaseAction | undefined) => v === redisKeysAction || v === redisFlagAction || v === redisCountersAction || v === redisHashAction || v === redisSetAction || v === redisScoresAction;

export function selectedDatabase(scope?: string[]): DatabaseAction | undefined {
  return scope?.find((s): s is DatabaseAction => Object.hasOwn(databaseOptions, s));
}

export function databaseCapabilities(capabilities: string[], window: string | undefined, settings: {
  objectList?: boolean;
  objectSize?: boolean;
  objectFields?: boolean;
  objectPaths?: boolean;
  objectVerify?: boolean;
  sshHealth?: boolean;
  sshRevision?: boolean;
  sshTree?: boolean;
  sftpVerify?: boolean;
  sftpText?: boolean;
  sftpRelease?: boolean;
  postgresMetadata?: boolean;
  postgresIndexes?: boolean;
  postgresForeignKey?: boolean;
  postgresStats?: boolean;
  mariadbMetadata?: boolean;
  panweiMetadata?: boolean;
  clickhouseMetadata?: boolean;
  starrocksMetadata?: boolean;
  trinoMetadata?: boolean;
  prestoMetadata?: boolean;
  sqlserverMetadata?: boolean;
  oracleMetadata?: boolean;
  mysqlMetadata?: boolean;
  mysqlIndexes?: boolean;
  hbaseFlag?: boolean;
  hbaseFlags?: boolean;
  redisKeys?: boolean;
  redisFlag?: boolean;
  redisCounters?: boolean;
  redisHashFlags?: boolean;
  redisSetMembers?: boolean;
  redisPublicScores?: boolean;
}) {
  const options = Object.values(databaseOptions);
  return [
    ...capabilities.filter((s) => !options.some((opt) => opt.capability === s)),
    ...options.filter((opt) => window === "main" && settings[opt.setting] === true).map((opt) => opt.capability),
  ];
}

export function supportsDatabaseAgent(agent: string) {
  return ["Claude Code", "Codex", "ACP · Gemini", "acp-v2"].includes(agent);
}

export function canPlanDatabase(agent: string, capabilities: string[], action: DatabaseAction = databaseAction) {
  return capabilities.includes("run.plan") && capabilities.includes(databaseOptions[action].capability)
    && supportsDatabaseAgent(agent);
}
