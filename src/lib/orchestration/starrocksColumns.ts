import { catalogSelection, type Selection } from "./catalogSelection";
import { starrocksAction, validStarrocks, type StarrocksTarget } from "./databaseSession";
import { fields } from "./workerOperation";

export type StarrocksScope = Selection<StarrocksTarget>;
interface Consent {
  exactAuthority: boolean;
  exactProjection: boolean;
}

export const starrocksColumns = catalogSelection<StarrocksTarget, Consent>({
  action: starrocksAction,
  subscriber: "starrocksOwner",
  reference: "starrocksTarget",
  evidence: "acknowledgeStarrocks",
  valid: validStarrocks,
  pins({ starrocks: p }) {
    return [
      p.release, p.sessionPort, p.rootSha256, p.certificateSha256,
      p.readerHost, p.tableId, ...p.columns.flatMap((column) => [column.dataType, Number(column.nullable)]),
    ];
  },
  confirm({ owner, target }, check) {
    if (!fields(check, 2) || check.exactAuthority !== true || check.exactProjection !== true) throw new Error();
    return {
      confirmed: true, metadataOnly: true, useHttpsWithVault: true, starrocksOwner: owner, targetRef: target.targetRef,
      database: target.database, schema: target.schema, table: target.table, columns: [...target.columns],
      starrocks: { ...target.starrocks, columns: target.starrocks.columns.map((column) => ({ ...column })) },
    };
  },
});
