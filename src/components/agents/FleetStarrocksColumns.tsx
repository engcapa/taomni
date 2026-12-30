import { CatalogReviewPanel } from "./CatalogControls";
import { useT } from "../../lib/i18n";
import { databaseStates, starrocksAction, type StarrocksTarget } from "../../lib/orchestration/databaseSession";
import { starrocksColumns } from "../../lib/orchestration/starrocksColumns";
import { endpoint } from "./FleetDatabaseTarget";
import { type DisclosureTask } from "./useDisclosureOwner";
import { type SelectionProps, useCatalogSelection, useSelectionOwner } from "./useCatalogSelection";

const notices = {
  dismissed: "orchestration.dbDismissed",
  expired: "orchestration.starrocksExpired",
  changed: "orchestration.starrocksChanged",
  unknown: "orchestration.starrocksUnknown",
  lost: "orchestration.starrocksLost",
} as const;

const states = {
  ...databaseStates,
  failed: "orchestration.starrocksFailed",
  permissions: "orchestration.starrocksPermissions",
  ready: "orchestration.starrocksReady",
  consumed: "orchestration.starrocksConsumed",
  unconfirmed: "orchestration.starrocksUnconfirmed",
} as const;

export function FleetStarrocksColumns(props: DisclosureTask) {
  const { owner, runnable } = useSelectionOwner(props, starrocksAction);
  if (!owner) return null;
  const { task, readOnly, generation, epoch } = props;
  const key = JSON.stringify([owner, generation, epoch, task.runId, task.id, task.revision, task.agentId,
    task.activeDispatchId, task.operationId, task.slotHeld, task.state, task.dispatchState, readOnly]);
  return <Panel key={key} {...props} owner={owner} runnable={runnable} />;
}

function Identity({ target }: { target: StarrocksTarget }) {
  const t = useT();
  const p = target.starrocks;
  return <dl className="space-y-1" data-testid="fleet-starrocks-identity">
    <dt>{t("orchestration.dbServer")}</dt>
    <dd className="break-all font-mono">{endpoint(target)}</dd>
    <dd>{t(target.environment === "test" ? "orchestration.dbTest" : "orchestration.dbDev")}</dd>
    <dt>{t("orchestration.starrocksFields", { count: target.columns.length })}</dt>
    <dd data-testid="fleet-starrocks-order">
      <ol className="list-decimal space-y-1 pl-5 font-mono">
        {target.columns.map((column, i) => <li className="break-all" key={column}>
          {column} · {t("orchestration.starrocksNumber", { number: i + 1, type: p.columns[i].dataType })}
          {" · "}{t(p.columns[i].nullable ? "orchestration.starrocksNullable" : "orchestration.starrocksRequired")}
        </li>)}
      </ol>
    </dd>
    <dt>{t("orchestration.starrocksPorts")}</dt>
    <dd>{t("orchestration.starrocksPortPair", { active: target.port, saved: p.sessionPort })}</dd>
    <dt>{t("orchestration.starrocksSource")}</dt>
    <dd className="break-all font-mono">{target.principal}@{p.readerHost}</dd>
    <dt>{t("orchestration.starrocksObjects")}</dt>
    <dd className="break-all font-mono">{t("orchestration.starrocksTable", { id: p.tableId })}</dd>
    <dt>{t("orchestration.starrocksRoot")}</dt>
    <dd className="break-all font-mono">{p.rootSha256}</dd>
    <dt>{t("orchestration.starrocksLeaf")}</dt>
    <dd className="break-all font-mono">{p.certificateSha256}</dd>
    <dt>{t("orchestration.starrocksDigest")}</dt>
    <dd className="break-all font-mono">{target.targetRef}</dd>
  </dl>;
}

const ids = {
  panel: "fleet-starrocks",
  list: "fleet-starrocks-list",
  refresh: "fleet-starrocks-refresh",
  cancel: "fleet-starrocks-cancel",
  notice: "fleet-starrocks-notice",
  recipient: "fleet-starrocks-recipient",
  role: "fleet-starrocks-role",
  projection: "fleet-starrocks-columns",
  start: "fleet-starrocks-start",
  dismiss: "fleet-starrocks-dismiss",
  review: "fleet-starrocks-review",
  history: "fleet-starrocks-history",
} as const;

const labels = {
  title: "orchestration.starrocksTitle",
  hint: "orchestration.starrocksHint",
  route: "orchestration.starrocksRoute",
  release: "orchestration.starrocksRelease",
  recipient: "orchestration.starrocksRecipient",
  role: "orchestration.starrocksRole",
  projection: "orchestration.starrocksColumns",
  both: "orchestration.starrocksBoth",
  dismiss: "orchestration.starrocksDismiss",
} as const;

function Panel(props: SelectionProps & { runnable: boolean }) {
  const view = useCatalogSelection(props, starrocksColumns);
  return <CatalogReviewPanel task={props.task} readOnly={props.readOnly} runnable={props.runnable}
    view={view} ids={ids} labels={labels} notices={notices} states={states}
    identity={view.target && <Identity target={view.target} />} />;
}
