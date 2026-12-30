import { catalogSelection, type Selection } from "./catalogSelection";
import { trinoAction, validTrino, type TrinoTarget } from "./databaseSession";
import { fields } from "./workerOperation";

export type TrinoScope = Selection<TrinoTarget>;
interface Consent {
  exactAuthority: boolean;
  exactProjection: boolean;
}

export const trinoColumns = catalogSelection<TrinoTarget, Consent>({
  action: trinoAction,
  subscriber: "trinoOwner",
  reference: "trinoTarget",
  evidence: "acknowledgeTrino",
  valid: validTrino,
  pins({ trino: p }) {
    return [
      p.release, p.connector, p.accessControl, p.rootSha256, p.certificateSha256,
      ...p.columns.flatMap((column) => [column.dataType, Number(column.nullable)]),
    ];
  },
  confirm({ owner, target }, check) {
    if (!fields(check, 2) || check.exactAuthority !== true || check.exactProjection !== true) throw new Error();
    return {
      confirmed: true, metadataOnly: true, useHttpsWithVault: true, readOnlyTransaction: true, acknowledgeSelectGrant: true,
      trinoOwner: owner, targetRef: target.targetRef,
      database: target.database, schema: target.schema, table: target.table, columns: [...target.columns],
      trino: { ...target.trino, columns: target.trino.columns.map((column) => ({ ...column })) },
    };
  },
});
