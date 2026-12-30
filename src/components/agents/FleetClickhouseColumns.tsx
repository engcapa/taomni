import { CatalogReviewPanel } from "./CatalogControls";
import { useT } from "../../lib/i18n";
import { databaseStates, clickhouseAction, type ClickhouseTarget } from "../../lib/orchestration/databaseSession";
import { clickhouseColumns } from "../../lib/orchestration/clickhouseColumns";
import { endpoint } from "./FleetDatabaseTarget";
import { type DisclosureTask } from "./useDisclosureOwner";
import { type SelectionProps, useCatalogSelection, useSelectionOwner } from "./useCatalogSelection";

const notices = {
  dismissed: "orchestration.dbDismissed",
  expired: "orchestration.clickhouseExpired",
  changed: "orchestration.clickhouseChanged",
  unknown: "orchestration.clickhouseUnknown",
  lost: "orchestration.clickhouseLost",
} as const;

const states = {
  ...databaseStates,
  failed: "orchestration.clickhouseFailed",
  permissions: "orchestration.clickhousePermissions",
  ready: "orchestration.clickhouseReady",
  consumed: "orchestration.clickhouseConsumed",
  unconfirmed: "orchestration.clickhouseUnconfirmed",
} as const;

export function FleetClickhouseColumns(props: DisclosureTask) {
  const { owner, runnable } = useSelectionOwner(props, clickhouseAction);
  if (!owner) return null;
  const { task, readOnly, generation, epoch } = props;
  const key = JSON.stringify([owner, generation, epoch, task.runId, task.id, task.revision, task.agentId,
    task.activeDispatchId, task.operationId, task.slotHeld, task.state, task.dispatchState, readOnly]);
  return <Panel key={key} {...props} owner={owner} runnable={runnable} />;
}

function Identity({ target }: { target: ClickhouseTarget }) {
  const t = useT();
  const p = target.clickhouse;
  return <dl className="space-y-1" data-testid="fleet-clickhouse-identity">
    <dt>{t("orchestration.dbServer")}</dt>
    <dd className="break-all font-mono">{endpoint(target)}</dd>
    <dd>{t(target.environment === "test" ? "orchestration.dbTest" : "orchestration.dbDev")}</dd>
    <dt>{t("orchestration.clickhouseFields", { count: target.columns.length })}</dt>
    <dd data-testid="fleet-clickhouse-order">
      <ol className="list-decimal space-y-1 pl-5 font-mono">
        {target.columns.map((column, i) => <li className="break-all" key={column}>
          {column} · {t("orchestration.clickhouseNumber", { number: i + 1, type: p.columnTypes[i] })}
        </li>)}
      </ol>
    </dd>
    <dt>{t("orchestration.clickhousePorts")}</dt>
    <dd>{t("orchestration.clickhousePortPair", { active: target.port, saved: p.sessionPort })}</dd>
    <dt>{t("orchestration.clickhouseProfile")}</dt>
    <dd className="break-all font-mono">{p.readerProfile}</dd>
    <dt>{t("orchestration.clickhouseObjects")}</dt>
    <dd className="break-all font-mono">{t("orchestration.clickhouseServer", { uuid: p.serverUuid })}</dd>
    <dd className="break-all font-mono">{t("orchestration.clickhouseDatabase", { uuid: p.databaseUuid })}</dd>
    <dd className="break-all font-mono">{t("orchestration.clickhouseTable", { uuid: p.tableUuid })}</dd>
    <dd className="break-words">{t("orchestration.clickhouseRevision", { version: p.metadataVersion })}</dd>
    <dt>{t("orchestration.clickhouseRoot")}</dt>
    <dd className="break-all font-mono">{p.rootSha256}</dd>
    <dt>{t("orchestration.clickhouseLeaf")}</dt>
    <dd className="break-all font-mono">{p.certificateSha256}</dd>
    <dt>{t("orchestration.clickhouseDigest")}</dt>
    <dd className="break-all font-mono">{target.targetRef}</dd>
  </dl>;
}

const ids = {
  panel: "fleet-clickhouse",
  list: "fleet-clickhouse-list",
  refresh: "fleet-clickhouse-refresh",
  cancel: "fleet-clickhouse-cancel",
  notice: "fleet-clickhouse-notice",
  recipient: "fleet-clickhouse-recipient",
  role: "fleet-clickhouse-role",
  projection: "fleet-clickhouse-columns",
  start: "fleet-clickhouse-start",
  dismiss: "fleet-clickhouse-dismiss",
  review: "fleet-clickhouse-review",
  history: "fleet-clickhouse-history",
} as const;

const labels = {
  title: "orchestration.clickhouseTitle",
  hint: "orchestration.clickhouseHint",
  route: "orchestration.clickhouseRoute",
  release: "orchestration.clickhouseRelease",
  recipient: "orchestration.clickhouseRecipient",
  role: "orchestration.clickhouseRole",
  projection: "orchestration.clickhouseColumns",
  both: "orchestration.clickhouseBoth",
  dismiss: "orchestration.clickhouseDismiss",
} as const;

function Panel(props: SelectionProps & { runnable: boolean }) {
  const view = useCatalogSelection(props, clickhouseColumns);
  return <CatalogReviewPanel task={props.task} readOnly={props.readOnly} runnable={props.runnable}
    view={view} ids={ids} labels={labels} notices={notices} states={states}
    identity={view.target && <Identity target={view.target} />} />;
}
