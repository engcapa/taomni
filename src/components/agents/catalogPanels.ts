// Each panel still checks its own action, original main subscription and
// approval protocol. Only the component lookup is shared.
import {
  clickhouseAction, mariaAction, panweiAction, pgStatsAction, starrocksAction, type DatabaseAction,
} from "../../lib/orchestration/databaseSession";
import { FleetMariaColumns } from "./FleetMariaColumns";
import { FleetPanweiColumns } from "./FleetPanweiColumns";
import { FleetClickhouseColumns } from "./FleetClickhouseColumns";
import { FleetPostgresStats } from "./FleetPostgresStats";
import { FleetStarrocksColumns } from "./FleetStarrocksColumns";

export const catalogPanels = {
  [mariaAction]: FleetMariaColumns,
  [panweiAction]: FleetPanweiColumns,
  [clickhouseAction]: FleetClickhouseColumns,
  [starrocksAction]: FleetStarrocksColumns,
  [pgStatsAction]: FleetPostgresStats,
} as const;

export function hasCatalogPanel(action: DatabaseAction | undefined): action is keyof typeof catalogPanels {
  return !!action && Object.hasOwn(catalogPanels, action);
}
