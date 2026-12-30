import { pgStatsAction, type PgStatsTarget } from "../../lib/orchestration/databaseSession";
import { discardStats, prepareStats, startStats, statsCatalog } from "../../lib/orchestration/postgresStats";
import { type Authority, type SelectionProps, useCatalogSelection, useSelectionOwner } from "./useCatalogSelection";
import type { DisclosureTask } from "./useDisclosureOwner";

export type StatsProps = SelectionProps;
export function useStatsOwner(props: DisclosureTask) {
  return useSelectionOwner(props, pgStatsAction);
}

const authority: Authority<PgStatsTarget> = {
  action: pgStatsAction,
  list: statsCatalog,
  prepare: prepareStats,
  discard: discardStats,
  start(scope, ticket, checks) {
    return startStats(scope, ticket, {
      noBusinessAccess: checks.exactAuthority,
      acceptApproximation: checks.exactProjection,
    });
  },
};

export function usePostgresStats(props: StatsProps) {
  const view = useCatalogSelection(props, authority);
  return {
    ...view,
    noBusinessAccess: view.exactAuthority, checkRole: view.checkAuthority,
    acceptApproximation: view.exactProjection, checkEstimate: view.checkProjection,
  };
}
