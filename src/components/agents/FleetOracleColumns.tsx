import { useId, useLayoutEffect, useRef, useState } from "react";
import { Button } from "../ui/Button";
import { CatalogReviewPanel } from "./CatalogControls";
import { useT } from "../../lib/i18n";
import { databaseStates, oracleAction, type OracleTarget } from "../../lib/orchestration/databaseSession";
import { oracleColumns } from "../../lib/orchestration/oracleColumns";
import { endpoint } from "./FleetDatabaseTarget";
import { type DisclosureTask } from "./useDisclosureOwner";
import { type SelectionProps, useCatalogSelection, useSelectionOwner } from "./useCatalogSelection";

const notices = {
  dismissed: "orchestration.dbDismissed",
  expired: "orchestration.oracleExpired",
  changed: "orchestration.oracleChanged",
  unknown: "orchestration.oracleUnknown",
  lost: "orchestration.oracleLost",
} as const;

const states = {
  ...databaseStates,
  failed: "orchestration.oracleFailed",
  permissions: "orchestration.oraclePermissions",
  ready: "orchestration.oracleReady",
  consumed: "orchestration.oracleConsumed",
  unconfirmed: "orchestration.oracleUnconfirmed",
} as const;

export function FleetOracleColumns(props: DisclosureTask) {
  const { owner, runnable } = useSelectionOwner(props, oracleAction);
  if (!owner) return null;
  const { task, readOnly, generation, epoch } = props;
  const key = JSON.stringify([owner, generation, epoch, task.runId, task.id, task.revision, task.agentId,
    task.activeDispatchId, task.operationId, task.slotHeld, task.state, task.dispatchState, readOnly]);
  return <Panel key={key} {...props} owner={owner} runnable={runnable} />;
}

function Identity({ target }: { target: OracleTarget }) {
  const t = useT();
  const p = target.oracle;
  return <dl className="space-y-1" data-testid="fleet-oracle-identity">
    <dt>{t("orchestration.dbServer")}</dt>
    <dd className="break-all font-mono">{endpoint(target)}</dd>
    <dd>{t(target.environment === "test" ? "orchestration.dbTest" : "orchestration.dbDev")}</dd>
    <dt>{t("orchestration.oracleFields", { count: target.columns.length })}</dt>
    <dd data-testid="fleet-oracle-order">
      <ol className="list-decimal space-y-1 pl-5 font-mono">
        {target.columns.map((column, i) => <li className="break-all" key={column}>
          {column} · {t("orchestration.oracleNumber", { number: i + 1, type: p.columns[i].dataType, bytes: p.columns[i].maxBytes })}
          {p.columns[i].dataType === "number" && " · " + t("orchestration.oracleDigits", { precision: p.columns[i].precision })}
          {" · "}{t(p.columns[i].nullable ? "orchestration.oracleNullable" : "orchestration.oracleRequired")}
        </li>)}
      </ol>
    </dd>
    <dt>{t("orchestration.oracleService")}</dt>
    <dd data-testid="fleet-oracle-service" className="break-all font-mono">{p.serviceId}</dd>
    <dt>{t("orchestration.oracleInstance")}</dt>
    <dd data-testid="fleet-oracle-instance" className="break-all font-mono">
      {t("orchestration.oracleLocation", {
        unique: p.dbUniqueName, instance: p.instanceName, pdb: p.pdbName, service: target.database, port: p.sessionPort,
      })}
    </dd>
    <dt>{t("orchestration.oracleObjects")}</dt>
    <dd className="break-all">{t("orchestration.oracleTable", {
      account: target.principal, userId: p.userId, schema: target.schema, ownerId: p.ownerId,
      table: target.table, object: p.objectId, data: p.dataObjectId,
    })}</dd>
    <dt>{t("orchestration.oracleDates")}</dt>
    <dd className="break-all font-mono">{p.createdAt} · {p.lastDdlAt}</dd>
    <dt>{t("orchestration.oracleChecks")}</dt>
    <dd>{t("orchestration.oracleLimits")}</dd>
    <dt>{t("orchestration.oracleRoot")}</dt>
    <dd className="break-all font-mono">{p.rootSha256}</dd>
    <dt>{t("orchestration.oracleLeaf")}</dt>
    <dd className="break-all font-mono">{p.certificateSha256}</dd>
    <dt>{t("orchestration.oracleDatabaseRoot")}</dt>
    <dd className="break-all font-mono">{p.databaseRootSha256}</dd>
    <dt>{t("orchestration.oracleTokenDigest")}</dt>
    <dd className="break-all font-mono">{p.tokenSha256}</dd>
    <dt>{t("orchestration.oracleDigest")}</dt>
    <dd className="break-all font-mono">{target.targetRef}</dd>
  </dl>;
}

const ids = {
  panel: "fleet-oracle",
  list: "fleet-oracle-list",
  refresh: "fleet-oracle-refresh",
  cancel: "fleet-oracle-cancel",
  notice: "fleet-oracle-notice",
  recipient: "fleet-oracle-recipient",
  role: "fleet-oracle-role",
  projection: "fleet-oracle-columns",
  start: "fleet-oracle-start",
  dismiss: "fleet-oracle-dismiss",
  review: "fleet-oracle-review",
  history: "fleet-oracle-history",
} as const;

const labels = {
  title: "orchestration.oracleTitle",
  hint: "orchestration.oracleHint",
  route: "orchestration.oracleRoute",
  release: "orchestration.oracleRelease",
  recipient: "orchestration.oracleRecipient",
  role: "orchestration.oracleRole",
  projection: "orchestration.oracleColumns",
  both: "orchestration.oracleBoth",
  dismiss: "orchestration.oracleDismiss",
} as const;

function Panel(props: SelectionProps & { runnable: boolean }) {
  const view = useCatalogSelection(props, oracleColumns);
  const t = useT();
  if (view.ticket?.needsOracleReader && view.target) {
    return <Enrollment key={view.ticket.review} {...props} view={view} target={view.target} />;
  }
  return <>
    {view.readerSaved && <p role="status" data-testid="fleet-oracle-saved">{t("orchestration.oracleSaved")}</p>}
    <CatalogReviewPanel task={props.task} readOnly={props.readOnly} runnable={props.runnable}
      view={view} ids={ids} labels={labels} notices={notices} states={states}
      identity={view.target && <Identity target={view.target} />} />
  </>;
}

type Catalog = ReturnType<typeof useCatalogSelection<OracleTarget>>;
const bindLabels = { ...labels, release: "orchestration.oracleEnroll", recipient: "orchestration.oracleBinding" };

function Enrollment(props: SelectionProps & { runnable: boolean; view: Catalog; target: OracleTarget }) {
  const { view } = props;
  const t = useT();
  const formatId = useId();
  const input = useRef<HTMLInputElement | null>(null);
  const [valid, setValid] = useState<boolean>();
  const [confirmed, checkGrant] = useState(false);
  useLayoutEffect(() => {
    const field = input.current;
    return () => { if (field) field.value = ""; };
  }, []);
  function validToken(value: string) {
    return /^[a-f0-9]{64}$/.test(value) && value !== "0".repeat(64);
  }
  function submit() {
    if (!input.current || !confirmed || !valid || view.busy || !props.runnable || props.readOnly) return;
    const token = input.current.value;
    if (!validToken(token)) return;
    input.current.value = "";
    checkGrant(false);
    setValid(undefined);
    void view.act("bind", token);
  }
  const fields = <>
    <p>{t("orchestration.oracleServiceOnly")}</p>
    <label className="block">
      {t("orchestration.oracleToken")}
      <input data-testid="fleet-oracle-token" type="password" ref={input} autoComplete="new-password"
        className="taomni-input mt-1 w-full" spellCheck={false} autoCapitalize="none"
        onKeyDown={(event) => {
          if (event.key !== "Enter" || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229
            || event.defaultPrevented || event.repeat || event.altKey || event.metaKey || event.ctrlKey || event.shiftKey) return;
          event.stopPropagation();
          event.preventDefault();
          submit();
        }}
        aria-invalid={valid === false} aria-describedby={formatId} onChange={(event) => {
          checkGrant(false);
          setValid(event.target.value ? validToken(event.target.value) : undefined);
        }} />
    </label>
    <p id={formatId} data-testid="fleet-oracle-format" role={valid === false ? "alert" : undefined}>
      {t(valid === false ? "orchestration.oracleTokenInvalid" : "orchestration.oracleFormat")}
    </p>
    <label className="flex min-h-6 items-start gap-2">
      <input type="checkbox" className="taomni-checkbox" data-testid="fleet-oracle-bind-confirm"
        checked={confirmed} disabled={!valid} onChange={(e) => checkGrant(e.target.checked)} />
      {t("orchestration.oracleServiceGrant")}
    </label>
  </>;
  const button = <Button data-testid="fleet-oracle-bind" variant="primary" busy={view.busy === "bind"}
    disabled={!!view.busy || !confirmed || !valid || !props.runnable || props.readOnly}
    onClick={submit}>{t("orchestration.oracleBind")}</Button>;
  return <CatalogReviewPanel task={props.task} readOnly={props.readOnly} runnable={props.runnable}
    view={view} ids={ids} labels={bindLabels} notices={notices} states={states}
    identity={<Identity target={props.target} />} enrollment={{ fields, submit: button }} />;
}
