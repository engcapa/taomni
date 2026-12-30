import { catalogSelection, type Selection } from "./catalogSelection";
import { prestoAction, validPresto, type PrestoTarget } from "./databaseSession";
import { fields } from "./workerOperation";

export type PrestoScope = Selection<PrestoTarget>;
interface Consent {
  exactAuthority: boolean;
  exactProjection: boolean;
}

export const prestoColumns = catalogSelection<PrestoTarget, Consent>({
  action: prestoAction,
  subscriber: "prestoOwner",
  reference: "prestoTarget",
  evidence: "acknowledgePresto",
  valid: validPresto,
  pins({ presto: p }) {
    return [
      p.release, p.nodeId, p.connector, p.accessControl, p.rootSha256, p.certificateSha256,
      ...p.columns.flatMap((column) => [column.dataType, Number(column.nullable)]),
    ];
  },
  confirm({ owner, target }, check) {
    if (!fields(check, 2) || check.exactAuthority !== true || check.exactProjection !== true) throw new Error();
    return {
      confirmed: true, metadataOnly: true, useHttpsWithVault: true, readOnlyTransaction: true, acknowledgeSelectGrant: true,
      singleCoordinator: true, prestoOwner: owner, targetRef: target.targetRef,
      database: target.database, schema: target.schema, table: target.table, columns: [...target.columns],
      presto: { ...target.presto, columns: target.presto.columns.map((column) => ({ ...column })) },
    };
  },
});
