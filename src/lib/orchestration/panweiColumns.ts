import { catalogSelection, type Selection } from "./catalogSelection";
import { panweiAction, validPanwei, type PanweiTarget } from "./databaseSession";
import { fields } from "./workerOperation";

export type PanweiScope = Selection<PanweiTarget>;
interface Consent {
  exactAuthority: boolean;
  exactProjection: boolean;
}

export const panweiColumns = catalogSelection<PanweiTarget, Consent>({
  action: panweiAction,
  subscriber: "panweiOwner",
  reference: "panweiTarget",
  evidence: "acknowledgePanwei",
  valid: validPanwei,
  pins({ panwei: p }) {
    return [
      p.release, p.versionFunction, p.versionSha256, p.rootSha256, p.certificateSha256,
      p.roleOid, p.databaseOid, p.namespaceOid, p.relationOid, p.fileNode, ...p.attributeNumbers,
    ];
  },
  confirm({ owner, target }, check) {
    if (!fields(check, 2) || check.exactAuthority !== true || check.exactProjection !== true) throw new Error();
    return {
      confirmed: true, metadataOnly: true, panweiOwner: owner, targetRef: target.targetRef,
      database: target.database, schema: target.schema, table: target.table, columns: [...target.columns],
      panwei: { ...target.panwei, attributeNumbers: [...target.panwei.attributeNumbers] },
    };
  },
});
