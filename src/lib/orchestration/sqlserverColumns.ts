import { catalogSelection, type Selection } from "./catalogSelection";
import { sqlserverAction, validSqlserver, type SqlserverTarget } from "./databaseSession";
import { fields } from "./workerOperation";

export type SqlserverScope = Selection<SqlserverTarget>;
interface Consent {
  exactAuthority: boolean;
  exactProjection: boolean;
}

export const sqlserverColumns = catalogSelection<SqlserverTarget, Consent>({
  action: sqlserverAction,
  subscriber: "sqlserverOwner",
  reference: "sqlserverTarget",
  evidence: "acknowledgeSqlserver",
  valid: validSqlserver,
  pins({ sqlserver: p }) {
    return [
      p.release, p.serverName, p.brokerGuid, p.databaseId, p.objectId, p.createdAt, p.modifiedAt,
      p.rootSha256, p.loginSidSha256,
      ...p.columns.flatMap((column) => [column.dataType, column.maxBytes, Number(column.nullable)]),
    ];
  },
  confirm({ owner, target }, check) {
    if (!fields(check, 2) || check.exactAuthority !== true || check.exactProjection !== true) throw new Error();
    return {
      confirmed: true, metadataOnly: true, useTlsWithVault: true, readOnlyDatabase: true, viewDefinitionOnly: true,
      dedicatedRoot: true, sqlserverOwner: owner, targetRef: target.targetRef,
      database: target.database, schema: target.schema, table: target.table, columns: [...target.columns],
      sqlserver: { ...target.sqlserver, columns: target.sqlserver.columns.map((column) => ({ ...column })) },
    };
  },
});
