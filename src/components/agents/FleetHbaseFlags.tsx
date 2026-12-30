import { useId, useLayoutEffect, useRef, useState } from "react";
import { Button } from "../ui/Button";
import { CatalogReviewPanel } from "./CatalogControls";
import { useT } from "../../lib/i18n";
import { databaseStates, hbaseFlagsAction, type HbaseFlagsTarget } from "../../lib/orchestration/databaseSession";
import { hbaseFlags } from "../../lib/orchestration/hbaseFlags";
import { flagDigest } from "../../lib/orchestration/hbaseFlagsTarget";
import { endpoint } from "./FleetDatabaseTarget";
import type { DisclosureTask } from "./useDisclosureOwner";
import { type SelectionProps, useCatalogSelection, useSelectionOwner } from "./useCatalogSelection";

const notices = {
  dismissed: "orchestration.dbDismissed",
  expired: "orchestration.hbaseFlagsExpired",
  changed: "orchestration.hbaseFlagsChanged",
  unknown: "orchestration.hbaseFlagsUnknown",
  lost: "orchestration.hbaseFlagsLost",
} as const;

const states = {
  ...databaseStates,
  failed: "orchestration.hbaseFlagsFailed",
  permissions: "orchestration.hbaseFlagsPermissions",
  ready: "orchestration.hbaseFlagsReady",
  consumed: "orchestration.hbaseFlagsConsumed",
  unconfirmed: "orchestration.hbaseFlagsUnconfirmed",
} as const;

const ids = {
  panel: "fleet-hbase-flags",
  list: "fleet-hbase-flags-list",
  refresh: "fleet-hbase-flags-refresh",
  cancel: "fleet-hbase-flags-cancel",
  notice: "fleet-hbase-flags-notice",
  recipient: "fleet-hbase-flags-recipient",
  role: "fleet-hbase-flags-role",
  projection: "fleet-hbase-flags-projection",
  start: "fleet-hbase-flags-start",
  dismiss: "fleet-hbase-flags-dismiss",
  review: "fleet-hbase-flags-review",
  history: "fleet-hbase-flags-history",
} as const;

const labels = {
  title: "orchestration.hbaseFlagsTitle",
  hint: "orchestration.hbaseFlagsHint",
  route: "orchestration.hbaseFlagsRoute",
  release: "orchestration.hbaseFlagsRelease",
  recipient: "orchestration.hbaseFlagsRecipient",
  role: "orchestration.hbaseFlagsRole",
  projection: "orchestration.hbaseFlagsProjection",
  both: "orchestration.hbaseFlagsBoth",
  dismiss: "orchestration.hbaseFlagsDismiss",
} as const;

export function FleetHbaseFlags(props: DisclosureTask) {
  const { owner, runnable } = useSelectionOwner(props, hbaseFlagsAction);
  if (!owner) return null;
  const { task, readOnly, generation, epoch } = props;
  const key = JSON.stringify([owner, generation, epoch, task.runId, task.id, task.revision, task.agentId,
    task.activeDispatchId, task.operationId, task.slotHeld, task.state, task.dispatchState, readOnly]);
  return <Panel key={key} {...props} owner={owner} runnable={runnable} />;
}

function Identity({ target }: { target: HbaseFlagsTarget }) {
  const t = useT();
  const p = target.hbaseFlags;
  return <dl className="space-y-1" data-testid="fleet-hbase-flags-identity">
    <dt>{t("orchestration.dbServer")}</dt>
    <dd className="break-all font-mono">{endpoint(target)}</dd>
    <dd>{t(target.environment === "test" ? "orchestration.dbTest" : "orchestration.dbDev")}</dd>
    <dt>{t("orchestration.hbaseFlagsColumn")}</dt>
    <dd className="break-all font-mono">{p.namespace}:{p.table} / {p.family}:{p.qualifier}</dd>
    <dt>{t("orchestration.hbaseFlagsRows", { count: p.cells.length })}</dt>
    <dd data-testid="fleet-hbase-flags-order">
      <ol className="list-decimal space-y-1 pl-5 font-mono">
        {p.cells.map((item) => <li key={item.name} className="break-all">
          {t("orchestration.hbaseFlagsPair", { row: item.row, name: item.name })}
        </li>)}
      </ol>
    </dd>
    <dt>{t("orchestration.hbaseFlagsService")}</dt>
    <dd data-testid="fleet-hbase-flags-service" className="break-all font-mono">{p.serviceId}</dd>
    <dt>{t("orchestration.hbaseFlagsCluster")}</dt>
    <dd data-testid="fleet-hbase-flags-cluster" className="break-all font-mono">{p.clusterId}</dd>
    <dt>{t("orchestration.hbaseFlagsAccount")}</dt>
    <dd className="break-all font-mono">{p.principalSha256}</dd>
    <dt>{t("orchestration.hbaseFlagsRoot")}</dt>
    <dd className="break-all font-mono">{p.rootSha256}</dd>
    <dt>{t("orchestration.hbaseFlagsLeaf")}</dt>
    <dd className="break-all font-mono">{p.certificateSha256}</dd>
    <dt>{t("orchestration.hbaseFlagsTokenHash")}</dt>
    <dd className="break-all font-mono">{p.tokenSha256}</dd>
    <dt>{t("orchestration.hbaseFlagsScope")}</dt>
    <dd data-testid="fleet-hbase-flags-scope" className="break-all font-mono">{target.scopeSha256}</dd>
    <dt>{t("orchestration.hbaseFlagsProfile")}</dt>
    <dd className="break-all font-mono">{target.targetRef}</dd>
    <dt>{t("orchestration.hbaseFlagsLimits")}</dt>
    <dd>{t("orchestration.hbaseFlagsConsistency")}</dd>
  </dl>;
}

function Panel(props: SelectionProps & { runnable: boolean }) {
  const view = useCatalogSelection(props, hbaseFlags);
  const t = useT();
  if (view.ticket?.needsFlagsReader && view.target) {
    return <Enrollment key={view.ticket.review} {...props} view={view} target={view.target} />;
  }
  return <>
    {view.readerSaved && <p role="status" data-testid="fleet-hbase-flags-saved">{t("orchestration.hbaseFlagsSaved")}</p>}
    <CatalogReviewPanel task={props.task} readOnly={props.readOnly} runnable={props.runnable}
      view={view} ids={ids} labels={labels} notices={notices} states={states}
      identity={view.target && <Identity target={view.target} />} />
  </>;
}

type Catalog = ReturnType<typeof useCatalogSelection<HbaseFlagsTarget>>;
const bindLabels = { ...labels, release: "orchestration.hbaseFlagsEnroll", recipient: "orchestration.hbaseFlagsBinding" };
type TokenState = "empty" | "checking" | "mismatch" | "match";

function Enrollment(props: SelectionProps & { runnable: boolean; view: Catalog; target: HbaseFlagsTarget }) {
  const { view, target } = props;
  const t = useT();
  const message = useId();
  const input = useRef<HTMLInputElement | null>(null);
  const sequence = useRef(0);
  const [state, setState] = useState<TokenState>("empty");
  const [agreed, setAgreed] = useState(false);
  useLayoutEffect(() => {
    const field = input.current;
    return () => {
      sequence.current++;
      if (field) field.value = "";
    };
  }, []);

  function verify(value: string) {
    const attempt = ++sequence.current;
    setAgreed(false);
    if (!/^[a-f0-9]{64}$/.test(value) || value === "0".repeat(64)) {
      setState(value ? "mismatch" : "empty");
      return;
    }
    setState("checking");
    void flagDigest(value).then((hash) => {
      if (sequence.current === attempt) setState(hash === target.hbaseFlags.tokenSha256 ? "match" : "mismatch");
    }, () => {
      if (sequence.current === attempt) setState("mismatch");
    });
  }

  const locked = !!view.busy || !props.runnable || props.readOnly;
  function submit() {
    if (!agreed || locked || state !== "match" || !input.current?.value) return;
    const token = input.current.value;
    input.current.value = "";
    verify("");
    void view.act("bind", token);
  }
  const fields = <>
    <p>{t("orchestration.hbaseFlagsServiceOnly")}</p>
    <label className="block">
      {t("orchestration.hbaseFlagsToken")}
      <input data-testid="fleet-hbase-flags-token" type="password" ref={input} autoComplete="new-password"
        className="taomni-input mt-1 w-full" autoCapitalize="none" spellCheck={false}
        aria-invalid={state === "mismatch"} aria-describedby={message}
        onChange={(event) => verify(event.currentTarget.value)}
        onKeyDown={(event) => {
          if (event.key !== "Enter" || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229
            || event.defaultPrevented || event.repeat || event.altKey || event.metaKey || event.ctrlKey || event.shiftKey) return;
          event.stopPropagation();
          event.preventDefault();
          submit();
        }} />
    </label>
    <p id={message} data-testid="fleet-hbase-flags-format" role={state === "mismatch" ? "alert" : "status"}>
      {t(state === "match" ? "orchestration.hbaseFlagsMatch" : state === "checking" ? "orchestration.hbaseFlagsChecking"
        : state === "mismatch" ? "orchestration.hbaseFlagsTokenInvalid" : "orchestration.hbaseFlagsFormat")}
    </p>
    <label className="flex min-h-6 items-start gap-2">
      <input type="checkbox" className="taomni-checkbox" data-testid="fleet-hbase-flags-bind-confirm"
        checked={agreed} disabled={state !== "match"} onChange={(event) => setAgreed(event.currentTarget.checked)} />
      {t("orchestration.hbaseFlagsServiceGrant")}
    </label>
  </>;
  const button = <Button data-testid="fleet-hbase-flags-bind" variant="primary" busy={view.busy === "bind"}
    disabled={locked || state !== "match" || !agreed}
    onClick={submit}>{t("orchestration.hbaseFlagsBind")}</Button>;
  return <CatalogReviewPanel task={props.task} readOnly={props.readOnly} runnable={props.runnable}
    view={view} ids={ids} labels={bindLabels} notices={notices} states={states}
    identity={<Identity target={target} />} enrollment={{ fields, submit: button }} />;
}
