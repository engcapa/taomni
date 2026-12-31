// Each panel still checks its own action, original main subscription and
// approval protocol. Only the component lookup is shared.
import {
  redisScoresAction, clickhouseAction, mariaAction, panweiAction, pgStatsAction, starrocksAction, trinoAction, prestoAction, sqlserverAction, oracleAction, hbaseFlagsAction, objectPathsAction, type DatabaseAction,
} from "../../lib/orchestration/databaseSession";
import { FleetMariaColumns } from "./FleetMariaColumns";
import { FleetPanweiColumns } from "./FleetPanweiColumns";
import { FleetClickhouseColumns } from "./FleetClickhouseColumns";
import { FleetPostgresStats } from "./FleetPostgresStats";
import { FleetStarrocksColumns } from "./FleetStarrocksColumns";
import { FleetTrinoColumns } from "./FleetTrinoColumns";
import { FleetPrestoColumns } from "./FleetPrestoColumns";
import { FleetSqlserverColumns } from "./FleetSqlserverColumns";
import { FleetOracleColumns } from "./FleetOracleColumns";
import { FleetObjectPaths } from "./FleetObjectPaths";
import { FleetRedisScores } from "./FleetRedisScores";
import { FleetHbaseFlags } from "./FleetHbaseFlags";

export const catalogPanels = {
  [mariaAction]: FleetMariaColumns,
  [panweiAction]: FleetPanweiColumns,
  [clickhouseAction]: FleetClickhouseColumns,
  [starrocksAction]: FleetStarrocksColumns,
  [trinoAction]: FleetTrinoColumns,
  [prestoAction]: FleetPrestoColumns,
  [sqlserverAction]: FleetSqlserverColumns,
  [oracleAction]: FleetOracleColumns,
  [objectPathsAction]: FleetObjectPaths,
  [redisScoresAction]: FleetRedisScores,
  [hbaseFlagsAction]: FleetHbaseFlags,
  [pgStatsAction]: FleetPostgresStats,
} as const;

export function hasCatalogPanel(action: DatabaseAction | undefined): action is keyof typeof catalogPanels {
  return !!action && Object.hasOwn(catalogPanels, action);
}
