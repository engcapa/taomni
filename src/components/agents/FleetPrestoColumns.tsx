import { CatalogReviewPanel } from "./CatalogControls";
import { useT } from "../../lib/i18n";
import { databaseStates, prestoAction, type PrestoTarget } from "../../lib/orchestration/databaseSession";
import { prestoColumns } from "../../lib/orchestration/prestoColumns";
import { endpoint } from "./FleetDatabaseTarget";
import { type DisclosureTask } from "./useDisclosureOwner";
import { type SelectionProps, useCatalogSelection, useSelectionOwner } from "./useCatalogSelection";

const notices = {
  dismissed: "orchestration.dbDismissed",
  expired: "orchestration.prestoExpired",
  changed: "orchestration.prestoChanged",
  unknown: "orchestration.prestoUnknown",
  lost: "orchestration.prestoLost",
} as const;

const states = {
  ...databaseStates,
  failed: "orchestration.prestoFailed",
  permissions: "orchestration.prestoPermissions",
  ready: "orchestration.prestoReady",
  consumed: "orchestration.prestoConsumed",
  unconfirmed: "orchestration.prestoUnconfirmed",
} as const;

export function FleetPrestoColumns(props: DisclosureTask) {
  const { owner, runnable } = useSelectionOwner(props, prestoAction);
  if (!owner) return null;
  const { task, readOnly, generation, epoch } = props;
  const key = JSON.stringify([owner, generation, epoch, task.runId, task.id, task.revision, task.agentId,
    task.activeDispatchId, task.operationId, task.slotHeld, task.state, task.dispatchState, readOnly]);
  return <Panel key={key} {...props} owner={owner} runnable={runnable} />;
}

function Identity({ target }: { target: PrestoTarget }) {
  const t = useT();
  const p = target.presto;
  return <dl className="space-y-1" data-testid="fleet-presto-identity">
    <dt>{t("orchestration.dbServer")}</dt>
    <dd className="break-all font-mono">{endpoint(target)}</dd>
    <dd>{t(target.environment === "test" ? "orchestration.dbTest" : "orchestration.dbDev")}</dd>
    <dt>{t("orchestration.prestoFields", { count: target.columns.length })}</dt>
    <dd data-testid="fleet-presto-order">
      <ol className="list-decimal space-y-1 pl-5 font-mono">
        {target.columns.map((column, i) => <li className="break-all" key={column}>
          {column} · {t("orchestration.prestoNumber", { number: i + 1, type: p.columns[i].dataType })}
          {" · "}{t(p.columns[i].nullable ? "orchestration.prestoNullable" : "orchestration.prestoRequired")}
        </li>)}
      </ol>
    </dd>
    <dt>{t("orchestration.prestoNode")}</dt>
    <dd data-testid="fleet-presto-node" className="break-all font-mono">{p.nodeId}</dd>
    <dt>{t("orchestration.prestoSource")}</dt>
    <dd className="break-all font-mono">{p.connector} · {p.accessControl}</dd>
    <dt>{t("orchestration.prestoObjects")}</dt>
    <dd className="break-all">{t("orchestration.prestoTable", {
      catalog: target.database, schema: target.schema, table: target.table,
    })}</dd>
    <dt>{t("orchestration.prestoTransaction")}</dt>
    <dd>{t("orchestration.prestoLimits")}</dd>
    <dt>{t("orchestration.prestoRoot")}</dt>
    <dd className="break-all font-mono">{p.rootSha256}</dd>
    <dt>{t("orchestration.prestoLeaf")}</dt>
    <dd className="break-all font-mono">{p.certificateSha256}</dd>
    <dt>{t("orchestration.prestoDigest")}</dt>
    <dd className="break-all font-mono">{target.targetRef}</dd>
  </dl>;
}

const ids = {
  panel: "fleet-presto",
  list: "fleet-presto-list",
  refresh: "fleet-presto-refresh",
  cancel: "fleet-presto-cancel",
  notice: "fleet-presto-notice",
  recipient: "fleet-presto-recipient",
  role: "fleet-presto-role",
  projection: "fleet-presto-columns",
  start: "fleet-presto-start",
  dismiss: "fleet-presto-dismiss",
  review: "fleet-presto-review",
  history: "fleet-presto-history",
} as const;

const labels = {
  title: "orchestration.prestoTitle",
  hint: "orchestration.prestoHint",
  route: "orchestration.prestoRoute",
  release: "orchestration.prestoRelease",
  recipient: "orchestration.prestoRecipient",
  role: "orchestration.prestoRole",
  projection: "orchestration.prestoColumns",
  both: "orchestration.prestoBoth",
  dismiss: "orchestration.prestoDismiss",
} as const;

function Panel(props: SelectionProps & { runnable: boolean }) {
  const view = useCatalogSelection(props, prestoColumns);
  return <CatalogReviewPanel task={props.task} readOnly={props.readOnly} runnable={props.runnable}
    view={view} ids={ids} labels={labels} notices={notices} states={states}
    identity={view.target && <Identity target={view.target} />} />;
}
