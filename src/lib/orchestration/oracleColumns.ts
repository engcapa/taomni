import { catalogSelection, type Selection } from "./catalogSelection";
import { oracleAction, validOracle, type OracleTarget } from "./databaseSession";
import { fields } from "./workerOperation";

export type OracleScope = Selection<OracleTarget>;
interface Consent {
  exactAuthority: boolean;
  exactProjection: boolean;
}

export const oracleColumns = catalogSelection<OracleTarget, Consent>({
  action: oracleAction,
  subscriber: "oracleOwner",
  reference: "oracleTarget",
  evidence: "acknowledgeOracle",
  valid: validOracle,
  pins({ oracle: p }) {
    return [
      p.release, p.serviceId, p.sessionPort, p.dbUniqueName, p.instanceName, p.pdbName,
      p.rootSha256, p.certificateSha256, p.databaseRootSha256, p.tokenSha256,
      p.userId, p.ownerId, p.objectId, p.dataObjectId, p.createdAt, p.lastDdlAt,
      ...p.columns.flatMap((column) => [column.dataType, column.maxBytes, column.precision, Number(column.nullable)]),
    ];
  },
  confirm({ owner, target }, check) {
    if (!fields(check, 2) || check.exactAuthority !== true || check.exactProjection !== true) throw new Error();
    return {
      confirmed: true, metadataOnly: true, useVaultServiceToken: true, readOnlyTransaction: true, publicReadGrant: true,
      serviceSideLogin: true, oracleOwner: owner, targetRef: target.targetRef,
      database: target.database, schema: target.schema, table: target.table, columns: [...target.columns],
      oracle: { ...target.oracle, columns: target.oracle.columns.map((column) => ({ ...column })) },
    };
  },
});
