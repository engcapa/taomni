import { CatalogReviewPanel } from "./CatalogControls";
import { useT } from "../../lib/i18n";
import { databaseStates, panweiAction, type PanweiTarget } from "../../lib/orchestration/databaseSession";
import { panweiColumns } from "../../lib/orchestration/panweiColumns";
import { endpoint } from "./FleetDatabaseTarget";
import { type DisclosureTask } from "./useDisclosureOwner";
import { type SelectionProps, useCatalogSelection, useSelectionOwner } from "./useCatalogSelection";

const notices = {
  dismissed: "orchestration.dbDismissed",
  expired: "orchestration.panweiExpired",
  changed: "orchestration.panweiChanged",
  unknown: "orchestration.panweiUnknown",
  lost: "orchestration.panweiLost",
} as const;

const states = {
  ...databaseStates,
  failed: "orchestration.panweiFailed",
  permissions: "orchestration.panweiPermissions",
  ready: "orchestration.panweiReady",
  consumed: "orchestration.panweiConsumed",
  unconfirmed: "orchestration.panweiUnconfirmed",
} as const;

export function FleetPanweiColumns(props: DisclosureTask) {
  const { owner, runnable } = useSelectionOwner(props, panweiAction);
  if (!owner) return null;
  const { task, readOnly, generation, epoch } = props;
  const key = JSON.stringify([owner, generation, epoch, task.runId, task.id, task.revision, task.agentId,
    task.activeDispatchId, task.operationId, task.slotHeld, task.state, task.dispatchState, readOnly]);
  return <Panel key={key} {...props} owner={owner} runnable={runnable} />;
}

function Identity({ target }: { target: PanweiTarget }) {
  const t = useT();
  const p = target.panwei;
  return <dl className="space-y-1" data-testid="fleet-panwei-identity">
    <dt>{t("orchestration.dbServer")}</dt>
    <dd className="break-all font-mono">{endpoint(target)}</dd>
    <dd>{t(target.environment === "test" ? "orchestration.dbTest" : "orchestration.dbDev")}</dd>
    <dt>{t("orchestration.panweiFields", { count: target.columns.length })}</dt>
    <dd data-testid="fleet-panwei-order">
      <ol className="list-decimal space-y-1 pl-5 font-mono">
        {target.columns.map((column, i) => <li className="break-all" key={column}>
          {column} · {t("orchestration.panweiNumber", { number: p.attributeNumbers[i] })}
        </li>)}
      </ol>
    </dd>
    <dt>{t("orchestration.panweiObjects")}</dt>
    <dd className="break-words">{t("orchestration.panweiRoleIds", { role: p.roleOid, database: p.databaseOid })}</dd>
    <dd className="break-words">{t("orchestration.panweiTableIds", {
      schema: p.namespaceOid, table: p.relationOid, file: p.fileNode,
    })}</dd>
    <dt>{t("orchestration.panweiVersion", { probe: p.versionFunction })}</dt>
    <dd className="break-all font-mono">{p.versionSha256}</dd>
    <dt>{t("orchestration.panweiRoot")}</dt>
    <dd className="break-all font-mono">{p.rootSha256}</dd>
    <dt>{t("orchestration.panweiLeaf")}</dt>
    <dd className="break-all font-mono">{p.certificateSha256}</dd>
    <dt>{t("orchestration.panweiDigest")}</dt>
    <dd className="break-all font-mono">{target.targetRef}</dd>
  </dl>;
}

const ids = {
  panel: "fleet-panwei",
  list: "fleet-panwei-list",
  refresh: "fleet-panwei-refresh",
  cancel: "fleet-panwei-cancel",
  notice: "fleet-panwei-notice",
  recipient: "fleet-panwei-recipient",
  role: "fleet-panwei-role",
  projection: "fleet-panwei-columns",
  start: "fleet-panwei-start",
  dismiss: "fleet-panwei-dismiss",
  review: "fleet-panwei-review",
  history: "fleet-panwei-history",
} as const;

const labels = {
  title: "orchestration.panweiTitle",
  hint: "orchestration.panweiHint",
  route: "orchestration.panweiRoute",
  release: "orchestration.panweiRelease",
  recipient: "orchestration.panweiRecipient",
  role: "orchestration.panweiRole",
  projection: "orchestration.panweiColumns",
  both: "orchestration.panweiBoth",
  dismiss: "orchestration.panweiDismiss",
} as const;

function Panel(props: SelectionProps & { runnable: boolean }) {
  const view = useCatalogSelection(props, panweiColumns);
  return <CatalogReviewPanel task={props.task} readOnly={props.readOnly} runnable={props.runnable}
    view={view} ids={ids} labels={labels} notices={notices} states={states}
    identity={view.target && <Identity target={view.target} />} />;
}
