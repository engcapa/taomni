import { CatalogReviewPanel } from "./CatalogControls";
import { useT } from "../../lib/i18n";
import { databaseStates, sqlserverAction, type SqlserverTarget } from "../../lib/orchestration/databaseSession";
import { sqlserverColumns } from "../../lib/orchestration/sqlserverColumns";
import { endpoint } from "./FleetDatabaseTarget";
import { type DisclosureTask } from "./useDisclosureOwner";
import { type SelectionProps, useCatalogSelection, useSelectionOwner } from "./useCatalogSelection";

const notices = {
  dismissed: "orchestration.dbDismissed",
  expired: "orchestration.sqlserverExpired",
  changed: "orchestration.sqlserverChanged",
  unknown: "orchestration.sqlserverUnknown",
  lost: "orchestration.sqlserverLost",
} as const;

const states = {
  ...databaseStates,
  failed: "orchestration.sqlserverFailed",
  permissions: "orchestration.sqlserverPermissions",
  ready: "orchestration.sqlserverReady",
  consumed: "orchestration.sqlserverConsumed",
  unconfirmed: "orchestration.sqlserverUnconfirmed",
} as const;

export function FleetSqlserverColumns(props: DisclosureTask) {
  const { owner, runnable } = useSelectionOwner(props, sqlserverAction);
  if (!owner) return null;
  const { task, readOnly, generation, epoch } = props;
  const key = JSON.stringify([owner, generation, epoch, task.runId, task.id, task.revision, task.agentId,
    task.activeDispatchId, task.operationId, task.slotHeld, task.state, task.dispatchState, readOnly]);
  return <Panel key={key} {...props} owner={owner} runnable={runnable} />;
}

function Identity({ target }: { target: SqlserverTarget }) {
  const t = useT();
  const p = target.sqlserver;
  return <dl className="space-y-1" data-testid="fleet-sqlserver-identity">
    <dt>{t("orchestration.dbServer")}</dt>
    <dd className="break-all font-mono">{endpoint(target)}</dd>
    <dd>{t(target.environment === "test" ? "orchestration.dbTest" : "orchestration.dbDev")}</dd>
    <dt>{t("orchestration.sqlserverFields", { count: target.columns.length })}</dt>
    <dd data-testid="fleet-sqlserver-order">
      <ol className="list-decimal space-y-1 pl-5 font-mono">
        {target.columns.map((column, i) => <li className="break-all" key={column}>
          {column} · {t("orchestration.sqlserverNumber", { number: i + 1, type: p.columns[i].dataType, bytes: p.columns[i].maxBytes })}
          {" · "}{t(p.columns[i].nullable ? "orchestration.sqlserverNullable" : "orchestration.sqlserverRequired")}
        </li>)}
      </ol>
    </dd>
    <dt>{t("orchestration.sqlserverInstance")}</dt>
    <dd data-testid="fleet-sqlserver-instance" className="break-all font-mono">{p.serverName}</dd>
    <dt>{t("orchestration.sqlserverBroker")}</dt>
    <dd className="break-all font-mono">{p.brokerGuid}</dd>
    <dt>{t("orchestration.sqlserverObjects")}</dt>
    <dd className="break-all">{t("orchestration.sqlserverTable", {
      database: target.database, schema: target.schema, table: target.table,
      db: p.databaseId, object: p.objectId,
    })}</dd>
    <dt>{t("orchestration.sqlserverDates")}</dt>
    <dd className="break-all font-mono">{p.createdAt} · {p.modifiedAt}</dd>
    <dt>{t("orchestration.sqlserverChecks")}</dt>
    <dd>{t("orchestration.sqlserverLimits")}</dd>
    <dt>{t("orchestration.sqlserverRoot")}</dt>
    <dd className="break-all font-mono">{p.rootSha256}</dd>
    <dt>{t("orchestration.sqlserverLoginSid")}</dt>
    <dd className="break-all font-mono">{p.loginSidSha256}</dd>
    <dt>{t("orchestration.sqlserverDigest")}</dt>
    <dd className="break-all font-mono">{target.targetRef}</dd>
  </dl>;
}

const ids = {
  panel: "fleet-sqlserver",
  list: "fleet-sqlserver-list",
  refresh: "fleet-sqlserver-refresh",
  cancel: "fleet-sqlserver-cancel",
  notice: "fleet-sqlserver-notice",
  recipient: "fleet-sqlserver-recipient",
  role: "fleet-sqlserver-role",
  projection: "fleet-sqlserver-columns",
  start: "fleet-sqlserver-start",
  dismiss: "fleet-sqlserver-dismiss",
  review: "fleet-sqlserver-review",
  history: "fleet-sqlserver-history",
} as const;

const labels = {
  title: "orchestration.sqlserverTitle",
  hint: "orchestration.sqlserverHint",
  route: "orchestration.sqlserverRoute",
  release: "orchestration.sqlserverRelease",
  recipient: "orchestration.sqlserverRecipient",
  role: "orchestration.sqlserverRole",
  projection: "orchestration.sqlserverColumns",
  both: "orchestration.sqlserverBoth",
  dismiss: "orchestration.sqlserverDismiss",
} as const;

function Panel(props: SelectionProps & { runnable: boolean }) {
  const view = useCatalogSelection(props, sqlserverColumns);
  return <CatalogReviewPanel task={props.task} readOnly={props.readOnly} runnable={props.runnable}
    view={view} ids={ids} labels={labels} notices={notices} states={states}
    identity={view.target && <Identity target={view.target} />} />;
}
