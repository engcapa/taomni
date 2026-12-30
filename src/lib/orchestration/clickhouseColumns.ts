import { catalogSelection, type Selection } from "./catalogSelection";
import { clickhouseAction, validClickhouse, type ClickhouseTarget } from "./databaseSession";
import { fields } from "./workerOperation";

export type ClickhouseScope = Selection<ClickhouseTarget>;
interface Consent {
  exactAuthority: boolean;
  exactProjection: boolean;
}

export const clickhouseColumns = catalogSelection<ClickhouseTarget, Consent>({
  action: clickhouseAction,
  subscriber: "clickhouseOwner",
  reference: "clickhouseTarget",
  evidence: "acknowledgeClickhouse",
  valid: validClickhouse,
  pins({ clickhouse: p }) {
    return [
      p.release, p.sessionPort, p.rootSha256, p.certificateSha256,
      p.serverUuid, p.databaseUuid, p.tableUuid, p.metadataVersion, p.readerProfile, ...p.columnTypes,
    ];
  },
  confirm({ owner, target }, check) {
    if (!fields(check, 2) || check.exactAuthority !== true || check.exactProjection !== true) throw new Error();
    return {
      confirmed: true, metadataOnly: true, clickhouseOwner: owner, targetRef: target.targetRef,
      database: target.database, schema: target.schema, table: target.table, columns: [...target.columns],
      clickhouse: { ...target.clickhouse, columnTypes: [...target.clickhouse.columnTypes] },
    };
  },
});
