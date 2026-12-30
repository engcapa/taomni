import { CatalogReviewPanel } from "./CatalogControls";
import { useT } from "../../lib/i18n";
import { databaseStates, trinoAction, type TrinoTarget } from "../../lib/orchestration/databaseSession";
import { trinoColumns } from "../../lib/orchestration/trinoColumns";
import { endpoint } from "./FleetDatabaseTarget";
import { type DisclosureTask } from "./useDisclosureOwner";
import { type SelectionProps, useCatalogSelection, useSelectionOwner } from "./useCatalogSelection";

const notices = {
  dismissed: "orchestration.dbDismissed",
  expired: "orchestration.trinoExpired",
  changed: "orchestration.trinoChanged",
  unknown: "orchestration.trinoUnknown",
  lost: "orchestration.trinoLost",
} as const;

const states = {
  ...databaseStates,
  failed: "orchestration.trinoFailed",
  permissions: "orchestration.trinoPermissions",
  ready: "orchestration.trinoReady",
  consumed: "orchestration.trinoConsumed",
  unconfirmed: "orchestration.trinoUnconfirmed",
} as const;

export function FleetTrinoColumns(props: DisclosureTask) {
  const { owner, runnable } = useSelectionOwner(props, trinoAction);
  if (!owner) return null;
  const { task, readOnly, generation, epoch } = props;
  const key = JSON.stringify([owner, generation, epoch, task.runId, task.id, task.revision, task.agentId,
    task.activeDispatchId, task.operationId, task.slotHeld, task.state, task.dispatchState, readOnly]);
  return <Panel key={key} {...props} owner={owner} runnable={runnable} />;
}

function Identity({ target }: { target: TrinoTarget }) {
  const t = useT();
  const p = target.trino;
  return <dl className="space-y-1" data-testid="fleet-trino-identity">
    <dt>{t("orchestration.dbServer")}</dt>
    <dd className="break-all font-mono">{endpoint(target)}</dd>
    <dd>{t(target.environment === "test" ? "orchestration.dbTest" : "orchestration.dbDev")}</dd>
    <dt>{t("orchestration.trinoFields", { count: target.columns.length })}</dt>
    <dd data-testid="fleet-trino-order">
      <ol className="list-decimal space-y-1 pl-5 font-mono">
        {target.columns.map((column, i) => <li className="break-all" key={column}>
          {column} · {t("orchestration.trinoNumber", { number: i + 1, type: p.columns[i].dataType })}
          {" · "}{t(p.columns[i].nullable ? "orchestration.trinoNullable" : "orchestration.trinoRequired")}
        </li>)}
      </ol>
    </dd>
    <dt>{t("orchestration.trinoSource")}</dt>
    <dd className="break-all font-mono">{p.connector} · {p.accessControl}</dd>
    <dt>{t("orchestration.trinoObjects")}</dt>
    <dd className="break-all">{t("orchestration.trinoTable", {
      catalog: target.database, schema: target.schema, table: target.table,
    })}</dd>
    <dt>{t("orchestration.trinoTransaction")}</dt>
    <dd>{t("orchestration.trinoLimits")}</dd>
    <dt>{t("orchestration.trinoRoot")}</dt>
    <dd className="break-all font-mono">{p.rootSha256}</dd>
    <dt>{t("orchestration.trinoLeaf")}</dt>
    <dd className="break-all font-mono">{p.certificateSha256}</dd>
    <dt>{t("orchestration.trinoDigest")}</dt>
    <dd className="break-all font-mono">{target.targetRef}</dd>
  </dl>;
}

const ids = {
  panel: "fleet-trino",
  list: "fleet-trino-list",
  refresh: "fleet-trino-refresh",
  cancel: "fleet-trino-cancel",
  notice: "fleet-trino-notice",
  recipient: "fleet-trino-recipient",
  role: "fleet-trino-role",
  projection: "fleet-trino-columns",
  start: "fleet-trino-start",
  dismiss: "fleet-trino-dismiss",
  review: "fleet-trino-review",
  history: "fleet-trino-history",
} as const;

const labels = {
  title: "orchestration.trinoTitle",
  hint: "orchestration.trinoHint",
  route: "orchestration.trinoRoute",
  release: "orchestration.trinoRelease",
  recipient: "orchestration.trinoRecipient",
  role: "orchestration.trinoRole",
  projection: "orchestration.trinoColumns",
  both: "orchestration.trinoBoth",
  dismiss: "orchestration.trinoDismiss",
} as const;

function Panel(props: SelectionProps & { runnable: boolean }) {
  const view = useCatalogSelection(props, trinoColumns);
  return <CatalogReviewPanel task={props.task} readOnly={props.readOnly} runnable={props.runnable}
    view={view} ids={ids} labels={labels} notices={notices} states={states}
    identity={view.target && <Identity target={view.target} />} />;
}
