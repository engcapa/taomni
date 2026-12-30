import { CatalogReviewPanel } from "./CatalogControls";
import { useT } from "../../lib/i18n";
import { databaseStates, mariaAction, type MariaTarget } from "../../lib/orchestration/databaseSession";
import { endpoint } from "./FleetDatabaseTarget";
import { type DisclosureTask } from "./useDisclosureOwner";
import { mariaColumns } from "../../lib/orchestration/mariaColumns";
import { type Authority, type SelectionProps, useCatalogSelection, useSelectionOwner } from "./useCatalogSelection";

const notices = {
  dismissed: "orchestration.dbDismissed",
  expired: "orchestration.mariaExpired",
  changed: "orchestration.mariaChanged",
  unknown: "orchestration.mariaUnknown",
  lost: "orchestration.mariaLost",
} as const;

const states = {
  ...databaseStates,
  failed: "orchestration.mariaFailed",
  permissions: "orchestration.mariaPermissions",
  ready: "orchestration.mariaReady",
  consumed: "orchestration.mariaConsumed",
  unconfirmed: "orchestration.mariaUnconfirmed",
} as const;

export function FleetMariaColumns(props: DisclosureTask) {
  const { owner, runnable } = useSelectionOwner(props, mariaAction);
  if (!owner) return null;
  const { task, readOnly, generation, epoch } = props;
  const key = JSON.stringify([owner, generation, epoch, task.runId, task.id, task.revision, task.agentId,
    task.activeDispatchId, task.operationId, task.slotHeld, task.state, task.dispatchState, readOnly]);
  return <Panel key={key} {...props} owner={owner} runnable={runnable} />;
}

function Identity({ target }: { target: MariaTarget }) {
  const t = useT();
  const pin = target.mariadb;
  return <dl className="space-y-1" data-testid="fleet-maria-identity">
    <dt>{t("orchestration.dbServer")}</dt>
    <dd className="break-all font-mono">{endpoint(target)}</dd>
    <dd>{t(target.environment === "test" ? "orchestration.dbTest" : "orchestration.dbDev")}</dd>
    <dt>{t("orchestration.mariaFields", { count: target.columns.length })}</dt>
    <dd data-testid="fleet-maria-order">
      <ol className="list-decimal space-y-1 pl-5 font-mono">
        {target.columns.map((column) => <li className="break-all" key={column}>{column}</li>)}
      </ol>
    </dd>
    <dt>{t("orchestration.mariaInstance", { serverId: pin.serverId })}</dt>
    <dd className="break-all font-mono">{pin.serverUidSha256}</dd>
    <dt>{t("orchestration.mariaObject", { created: new Date(pin.createdUnix * 1000).toISOString() })}</dt>
    <dd className="break-all font-mono">{pin.tableTagSha256}</dd>
    <dt>{t("orchestration.mariaRoot")}</dt>
    <dd className="break-all font-mono">{pin.rootSha256}</dd>
    <dt>{t("orchestration.mariaDigest")}</dt>
    <dd className="break-all font-mono">{target.targetRef}</dd>
  </dl>;
}

const ids = {
  panel: "fleet-maria",
  list: "fleet-maria-list",
  refresh: "fleet-maria-refresh",
  cancel: "fleet-maria-cancel",
  notice: "fleet-maria-notice",
  recipient: "fleet-maria-recipient",
  role: "fleet-maria-role",
  projection: "fleet-maria-columns",
  start: "fleet-maria-start",
  dismiss: "fleet-maria-dismiss",
  review: "fleet-maria-review",
  history: "fleet-maria-history",
} as const;

const labels = {
  title: "orchestration.mariaTitle",
  hint: "orchestration.mariaHint",
  route: "orchestration.mariaRoute",
  release: "orchestration.mariaRelease",
  recipient: "orchestration.mariaRecipient",
  role: "orchestration.mariaRole",
  projection: "orchestration.mariaColumns",
  both: "orchestration.mariaBoth",
  dismiss: "orchestration.mariaDismiss",
} as const;

const authority: Authority<MariaTarget> = {
  ...mariaColumns,
  start(scope, ticket, checks) {
    return mariaColumns.start(scope, ticket, {
      exactAuthority: checks.exactAuthority,
      columnsOnly: checks.exactProjection,
    });
  },
};

function Panel(props: SelectionProps & { runnable: boolean }) {
  const view = useCatalogSelection(props, authority);
  return <CatalogReviewPanel task={props.task} readOnly={props.readOnly} runnable={props.runnable}
    view={view} ids={ids} labels={labels} notices={notices} states={states}
    identity={view.target && <Identity target={view.target} />} />;
}
