import { fields } from "./workerOperation";
import { catalogSelection, type Selection } from "./catalogSelection";
import { mariaAction, validMaria, type MariaTarget } from "./databaseSession";

export type MariaScope = Selection<MariaTarget>;
interface Consent {
  exactAuthority: boolean;
  columnsOnly: boolean;
}

export const mariaColumns = catalogSelection<MariaTarget, Consent>({
  action: mariaAction,
  subscriber: "mariadbOwner",
  reference: "mariadbTarget",
  evidence: "acknowledgeMariadb",
  valid: validMaria,
  pins({ mariadb: p }) {
    return [p.serverVersion, p.accountHost, p.serverId, p.serverUidSha256, p.rootSha256, p.createdUnix, p.tableTagSha256];
  },
  confirm({ owner, target }, check) {
    if (!fields(check, 2) || check.exactAuthority !== true || check.columnsOnly !== true) throw new Error();
    return {
      confirmed: true, columnsOnly: true, mariadbOwner: owner, targetRef: target.targetRef,
      database: target.database, table: target.table, columns: [...target.columns], mariadb: { ...target.mariadb },
    };
  },
});
