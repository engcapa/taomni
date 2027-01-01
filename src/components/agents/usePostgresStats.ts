import { pgStatsAction, type PgStatsTarget } from "../../lib/orchestration/databaseSession";
import { discardStats, prepareStats, startStatsReceipt, statsCatalog } from "../../lib/orchestration/postgresStats";
import { useDatabaseOwner, useDatabaseSelection, type DatabaseAuthority } from "./useDatabaseSelection";
import type { SelectionProps } from "./useCatalogSelection";
import type { DisclosureTask } from "./useDisclosureOwner";

export type StatsProps = SelectionProps;
export function useStatsOwner(props: DisclosureTask) {
  return useDatabaseOwner(props, pgStatsAction);
}

const authority: DatabaseAuthority<PgStatsTarget> = {
  action: pgStatsAction,
  list: statsCatalog,
  prepare: prepareStats,
  discard: discardStats,
  startReceipt(scope, ticket, checks, previous) {
    return startStatsReceipt(scope, ticket, {
      noBusinessAccess: checks.exactAuthority,
      acceptApproximation: checks.exactProjection,
    }, previous);
  },
};

export function usePostgresStats(props: StatsProps) {
  const view = useDatabaseSelection(props, authority);
  return {
    ...view,
    noBusinessAccess: view.exactAuthority, checkRole: view.checkAuthority,
    acceptApproximation: view.exactProjection, checkEstimate: view.checkProjection,
  };
}
