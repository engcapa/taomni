import { fields } from "./workerOperation";
import { catalogSelection, type Selection, type SelectionTicket } from "./catalogSelection";
import { pgStatsAction, validPgStats, type PgStatsTarget } from "./databaseSession";

export type StatsScope = Selection<PgStatsTarget>;
export type StatsTicket = SelectionTicket;
export { selectionHistory as statsHistory } from "./catalogSelection";

interface Consent {
  noBusinessAccess: boolean;
  acceptApproximation: boolean;
}

const policy = catalogSelection<PgStatsTarget, Consent>({
  action: pgStatsAction,
  subscriber: "statsOwner",
  reference: "statsTarget",
  evidence: "acknowledgeRelationStats",
  valid: validPgStats,
  pins({ relationStats: pin }) {
    return [pin.databaseOid, pin.namespaceOid, pin.relationOid, pin.fileNode];
  },
  confirm({ owner, target }, check) {
    if (!fields(check, 2) || check.noBusinessAccess !== true || check.acceptApproximation !== true) throw new Error();
    return {
      confirmed: true, acceptApproximation: true, noBusinessAccess: true,
      statsOwner: owner, targetRef: target.targetRef, database: target.database,
      schema: target.schema, table: target.table, relationStats: { ...target.relationStats },
    };
  },
});

export const {
  list: statsCatalog, prepare: prepareStats, discard: discardStats, start: startStats, startReceipt: startStatsReceipt,
} = policy;
