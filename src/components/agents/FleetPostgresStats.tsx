import { CatalogReviewPanel } from "./CatalogControls";
import { useT } from "../../lib/i18n";
import { databaseStates, type PgStatsTarget } from "../../lib/orchestration/databaseSession";
import { endpoint } from "./FleetDatabaseTarget";
import { type DisclosureTask } from "./useDisclosureOwner";
import { usePostgresStats, useStatsOwner, type StatsProps } from "./usePostgresStats";

const notices = {
  dismissed: "orchestration.dbDismissed",
  expired: "orchestration.pgStatsExpired",
  changed: "orchestration.pgStatsChanged",
  unknown: "orchestration.pgStatsUnknown",
  lost: "orchestration.pgStatsLost",
} as const;

const states = {
  ...databaseStates,
  failed: "orchestration.pgStatsFailed",
  permissions: "orchestration.pgStatsPermissions",
  ready: "orchestration.pgStatsReady",
  consumed: "orchestration.pgStatsConsumed",
  unconfirmed: "orchestration.pgStatsUnconfirmed",
} as const;

export function FleetPostgresStats(props: DisclosureTask) {
  const { owner, runnable } = useStatsOwner(props);
  if (!owner) return null;
  const { task, readOnly, generation, epoch } = props;
  const key = JSON.stringify([owner, generation, epoch, task.runId, task.id, task.revision, task.agentId,
    task.activeDispatchId, task.operationId, task.slotHeld, task.state, task.dispatchState, readOnly]);
  return <Panel key={key} {...props} owner={owner} runnable={runnable} />;
}

function Identity({ target }: { target: PgStatsTarget }) {
  const t = useT();
  return <dl className="space-y-1" data-testid="fleet-pg-stats-identity">
    <dt>{t("orchestration.dbServer")}</dt>
    <dd className="break-all font-mono">{endpoint(target)}</dd>
    <dd>{t(target.environment === "test" ? "orchestration.dbTest" : "orchestration.dbDev")}</dd>
    <dt>{t("orchestration.pgStatsPins")}</dt>
    <dd className="font-mono">{t("orchestration.pgStatsPinValues", { ...target.relationStats })}</dd>
    <dt>{t("orchestration.pgStatsDigest")}</dt>
    <dd className="break-all font-mono">{target.targetRef}</dd>
  </dl>;
}

const ids = {
  panel: "fleet-pg-stats",
  list: "fleet-pg-stats-list",
  refresh: "fleet-pg-stats-refresh",
  cancel: "fleet-pg-stats-cancel",
  notice: "fleet-pg-stats-notice",
  recipient: "fleet-pg-stats-recipient",
  role: "fleet-pg-stats-role",
  projection: "fleet-pg-stats-estimates",
  start: "fleet-pg-stats-start",
  dismiss: "fleet-pg-stats-dismiss",
  review: "fleet-pg-stats-review",
  history: "fleet-pg-stats-history",
} as const;

const labels = {
  title: "orchestration.pgStatsTitle",
  hint: "orchestration.pgStatsHint",
  route: "orchestration.pgStatsRoute",
  release: "orchestration.pgStatsRelease",
  recipient: "orchestration.pgStatsRecipient",
  role: "orchestration.pgStatsRole",
  projection: "orchestration.pgStatsEstimates",
  both: "orchestration.pgStatsBoth",
  dismiss: "orchestration.pgStatsDismiss",
} as const;

function Panel(props: StatsProps & { runnable: boolean }) {
  const view = usePostgresStats(props);
  return <CatalogReviewPanel task={props.task} readOnly={props.readOnly} runnable={props.runnable}
    view={view} ids={ids} labels={labels} notices={notices} states={states}
    identity={view.target && <Identity target={view.target} />} />;
}
