import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import {
  disclosures, seriesDisclosures, inspectDebug, readDebug, startDebug, stopDebug, validQuestion, withdrawDebug,
  type ExpectedStep, type Audience, type Consent, type Offer, type Page, type RecordRow,
} from "../../lib/orchestration/debugStep";
import { debugReceipts, retiredDebugIds } from "../../lib/orchestration/debugReceipts";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { canApproveLocal, debugSeries, debugStep } from "../../lib/orchestration/localPlan";
import { jobStates } from "../../lib/orchestration/workspaceJob";
import { useT } from "../../lib/i18n";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";

interface Props {
  task: OrchestrationTask;
  generation: string;
  epoch: number;
  readOnly: boolean;
}

const actions = {
  publicSource: "orchestration.debugPublic",
  compileAndRun: "orchestration.debugExecute",
  breakAndStep: "orchestration.debugBreak",
  inspectLocals: "orchestration.debugLocals",
  evaluateVariable: "orchestration.debugEvaluate",
  releaseValues: "orchestration.debugRelease",
} as const;
const batchActions = {
  ...actions,
  breakAndStep: "orchestration.stepsAdvance",
  inspectLocals: "orchestration.stepsInspect",
  evaluateVariable: "orchestration.stepsEvaluate",
  releaseValues: "orchestration.stepsShare",
} as const;
const states = {
  ...jobStates,
  reading: "orchestration.debugReading",
  ready: "orchestration.debugReady",
  consumed: "orchestration.debugConsumed",
  failed: "orchestration.debugFailed",
} as const;
const messages = {
  failed: "orchestration.debugFailed",
  denied: "orchestration.debugDenied",
  discarded: "orchestration.debugDismissed",
  expired: "orchestration.debugTimeout",
  unknown: "orchestration.debugUnknown",
  recover: "orchestration.debugRecover",
} as const;

function current(props: Props, state: ReturnType<typeof fleet.getState>) {
  const { task, generation, readOnly } = props;
  const selected = state.tasks.filter((item) => item.id === task.id);
  const row = selected[0];
  if (state.selectedTaskId !== task.id || selected.length !== 1 || row?.slotHeld !== true ||
      state.tasks.some(item => item !== row && item.activeDispatchId === row.activeDispatchId) ||
      state.runs.filter(run => run.id === row.runId).length !== 1) return false;
  return !readOnly && !!row && !row.planOnly && row.id === task.id && row.revision === task.revision
    && !!row.activeDispatchId && row.activeDispatchId === task.activeDispatchId && row.runId === task.runId
    && row.agentId === task.agentId && row.dispatchState === "active" && row.state === "running"
    && state.runs.some((run) => run.id === row.runId && run.state === "active")
    && state.generation === generation && state.connected && !state.loading && state.windowLabel === "main"
    && canApproveLocal(row, state.capabilities, debugStep);
}

function unlocked(epoch: number, state: ReturnType<typeof vault.getState>) {
  return state.state === "unlocked" && !state.requiresUnlock && !state.transitionPending && state.securityEpoch === epoch;
}

export function FleetDebugStep(props: Props) {
  const [retired] = useState(retiredDebugIds);
  const [session, reset] = useState(0);
  const sub = fleet((state) => state.subscriptionId);
  const active = fleet((state) => current(props, state));
  const allowSteps = fleet((state) => state.capabilities.includes(debugSeries));
  const allowed = vault((state) => unlocked(props.epoch, state));
  if (!sub || !active || !allowed) return null;
  const { task, epoch, generation } = props;
  const key = JSON.stringify([session, sub, generation, epoch, task.id, task.agentId, task.runId, task.revision, task.activeDispatchId, allowSteps]);
  return <DebugOwner key={key} {...props} subscriptionId={sub} allowSteps={allowSteps}
    retired={retired} invalidate={() => reset(n => n + 1)} />;
}

type Intent = "inspect" | "withdraw" | "start" | "status" | "stop";
type Focus = "path" | "dismiss" | "refresh" | "stop";
type Notice = keyof typeof messages;
const pendingState = (state: RecordRow["state"]) => state === "reading" || state === "ready" || state === "cancelling";

function DebugOwner(props: Props & {
  subscriptionId: string; allowSteps: boolean; retired: ReturnType<typeof retiredDebugIds>; invalidate: () => void;
}) {
  const t = useT();
  const { generation, task, subscriptionId, allowSteps } = props;
  const [owner] = useState<Audience>(() => ({
    generation, runId: task.runId, taskId: task.id, agentId: task.agentId,
    subscriptionId, dispatchId: task.activeDispatchId ?? null,
  }));
  const [receipts] = useState(() => debugReceipts(owner, props.retired));
  const intro = useId();
  const [path, setPath] = useState("");
  const [line, setLine] = useState("");
  const [name, setName] = useState("");
  const [count, setCount] = useState(1);
  const [offer, setOffer] = useState<Offer>();
  const [checks, setChecks] = useState<Consent[]>([]);
  const [page, setPage] = useState<Page>();
  const [notice, setNotice] = useState<Notice>();
  const [busy, setBusy] = useState<Intent>();
  const held = useRef<Offer | undefined>(undefined);
  const accepted = useRef<ExpectedStep | undefined>(undefined);
  const active = useRef(false);
  const sequence = useRef(0);
  const pending = useRef<Intent | undefined>(undefined);
  const focus = useRef<Focus | undefined>(undefined);
  const field = useRef<HTMLInputElement>(null);
  const dismiss = useRef<HTMLButtonElement>(null);
  const refresh = useRef<HTMLButtonElement>(null);
  const stop = useRef<HTMLButtonElement>(null);
  const expired = useDeadline(offer?.expiresAtMs);
  const stoppable = receipts.stoppable();
  const late = useDeadline(stoppable?.expiresAtMs ?? page?.current?.expiresAtMs);
  const question = { relativePath: path, line: Number(line), variable: name,
    ...(allowSteps && count !== 1 ? { stepCount: count } : {}) };
  const multiple = offer?.target.view === "debugSteps";
  const complete = checks.length === (multiple ? seriesDisclosures.length : disclosures.length);
  const usable = /^[1-9][0-9]{0,2}$/.test(line) && validQuestion(question);
  const live = page?.items.find((row) => row.dispatchId === owner.dispatchId && pendingState(row.state));
  const open = !!page && !live && !offer;
  const same = (id: number) => active.current && sequence.current === id && current(props, fleet.getState())
    && fleet.getState().capabilities.includes(debugSeries) === allowSteps
    && fleet.getState().subscriptionId === subscriptionId && unlocked(props.epoch, vault.getState());

  function release() {
    held.current = undefined;
    setOffer(undefined);
    setChecks([]);
  }

  async function perform(intent: Intent, background = false) {
    // A stop with the proven original ID can supersede any status read,
    // including the first one after start. Only the newer ticket can publish.
    const replaceRead = !background && pending.current === "status" && intent === "stop";
    if (!same(sequence.current) || (pending.current && !replaceRead) || (intent === "inspect" && (!open || !usable))
      || (intent === "start" && (expired || !offer || !complete))
      || (intent === "withdraw" && !offer) || (intent === "stop" && (!stoppable || late))) return;
    const id = ++sequence.current;
    pending.current = intent;
    if (!background) {
      setBusy(intent);
      setNotice(undefined);
    }
    let redirect: Focus = "refresh";
    try {
      if (intent === "inspect") {
        const fresh = await inspectDebug(owner, question);
        if (!same(id)) {
          void withdrawDebug(owner, fresh).catch(() => {});
          return;
        }
        held.current = fresh;
        setOffer(fresh);
        setChecks([]);
        redirect = "dismiss";
      } else if (intent === "withdraw" && offer) {
        release();
        await withdrawDebug(owner, offer);
        if (!same(id)) return;
        setNotice("discarded");
        redirect = "path";
      } else {
        if (intent === "start" && offer) {
          release();
          setPage(undefined);
          const { line, variable, targetDigest, stepCount } = offer.target;
          accepted.current = { line, variable, targetDigest, ...(multiple ? { stepCount } : {}) };
          const before = Date.now();
          const receipt = await startDebug(owner, offer, checks);
          if (!same(id)) {
            props.retired.close(receipt.operationId);
            return;
          }
          receipts.started(offer.review, receipt, before);
          accepted.current = { line, variable, ...receipt };
          pending.current = "status";
          setBusy("status");
        }
        if (intent === "stop" && stoppable) {
          setPage(undefined);
          receipts.beginStop(stoppable.operationId);
          const reply = await stopDebug(owner, stoppable.operationId);
          if (!same(id)) return;
          receipts.stopped(stoppable.operationId, reply);
          accepted.current = undefined;
        }
        const receipt = await readDebug(owner, accepted.current, allowSteps);
        if (!same(id)) return;
        receipts.status(receipt);
        setPage(receipt);
        const live = receipt.current;
        if (!live) accepted.current = undefined;
        else if (live.sample) {
          // Recovery may first see an already-running original subscription.
          // Keep its approved locations and variable fixed, never its values.
          const { operationId, expiresAtMs, targetDigest, stepCount, sample } = live;
          accepted.current = { operationId, expiresAtMs, targetDigest, stepCount, variable: sample.variable,
            line: "view" in sample ? sample.stops[0].line : sample.line };
        }
        redirect = live ? "stop" : "path";
      }
    } catch {
      if (!same(id)) return;
      release();
      setPage(undefined);
      setNotice(receipts.stoppable() ? "recover" : intent === "status" ? "failed" : intent === "inspect" ? "denied" : "unknown");
    } finally {
      if (same(id)) {
        if (!background) focus.current = redirect;
        pending.current = undefined;
        setBusy(undefined);
      }
    }
  }

  useLayoutEffect(() => {
    active.current = true;
    // Store changes can be coalesced into a single render. Revoke the
    // original ticket synchronously, even if the same ID is then restored.
    const recheck = () => {
      if (!active.current || same(sequence.current)) return;
      active.current = false;
      receipts.release();
      props.invalidate();
    };
    const unsubscribe = fleet.subscribe(recheck);
    const leaveVault = vault.subscribe(recheck);
    return () => {
      unsubscribe();
      leaveVault();
      active.current = false;
      receipts.release();
      sequence.current++;
      pending.current = undefined;
      const snapshot = held.current;
      held.current = undefined;
      if (snapshot) void withdrawDebug(owner, snapshot).catch(() => {});
    };
  }, [owner, receipts]);

  useLayoutEffect(() => {
    if (!late || (busy && busy !== "status")) return;
    if (pending.current === "status") {
      // The first read may never resolve. Expiry retires the ID and lets
      // the owner explicitly check again without accepting a late sample.
      sequence.current++;
      pending.current = undefined;
      setBusy(undefined);
      setNotice("failed");
    }
    receipts.release();
    accepted.current = undefined;
    setPage(previous => previous?.current ? { ...previous, current: null } : previous);
    setNotice(previous => previous === "recover" ? "failed" : previous);
  }, [late, busy, receipts]);

  useLayoutEffect(() => {
    if (busy || !focus.current) return;
    const target = { path: field, dismiss, refresh, stop }[focus.current];
    focus.current = undefined;
    (target.current ?? refresh.current)?.focus();
  });

  useLayoutEffect(() => {
    if (!expired || !offer || held.current !== offer || busy) return;
    release();
    focus.current = "path";
    setNotice("expired");
    void withdrawDebug(owner, offer).catch(() => {});
  }, [expired, offer, busy, owner]);

  useEffect(() => {
    if (busy || offer || !live) return;
    const timer = window.setTimeout(() => void perform("status", true), late ? 50 : 1200);
    return () => window.clearTimeout(timer);
  });

  const target = offer?.target;
  const sample = late || busy ? undefined : page?.current?.sample;

  return (
    <section data-testid="fleet-debug" aria-busy={!!busy} aria-describedby={intro} className="space-y-2 break-words"
      onKeyDown={(event) => {
        if (event.defaultPrevented || event.repeat || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
        if (event.key === "Escape" && offer) {
          event.preventDefault();
          event.stopPropagation();
          if (!busy) void perform("withdraw");
        }
      }}>
      <h4 className="font-medium">{t(allowSteps ? "orchestration.stepsTitle" : "orchestration.debugTitle")}</h4>
      <p id={intro} className="text-[var(--taomni-text-muted)]">{t("orchestration.debugScope")}</p>
      {!offer && <div className="flex flex-wrap gap-2">
        <Button ref={refresh} data-testid="fleet-debug-refresh" disabled={!!busy} onClick={() => void perform("status")}>
          {t("orchestration.debugRefresh")}
        </Button>
        {stoppable && !late && <Button ref={stop} variant="danger" data-testid="fleet-debug-stop" disabled={!!busy && busy !== "status"}
          onClick={() => void perform("stop")}>{t(!page?.current ? "orchestration.debugStopOrWithdraw" : page.current.state === "ready"
            ? "orchestration.debugRevoke" : "orchestration.debugStop")}</Button>}
      </div>}
      {open && <fieldset className="space-y-2" disabled={!!busy}>
        <legend>{t("orchestration.debugInputs")}</legend>
        <p className="text-[var(--taomni-text-muted)]">{t("orchestration.debugSyntax")}</p>
        <label className="block">{t("orchestration.debugPath")}
          <input className="taomni-input w-full" ref={field} data-testid="fleet-debug-path" value={path}
            maxLength={512} autoComplete="off" spellCheck={false} placeholder="src/sum.public.c"
            onChange={(e) => setPath(e.target.value)} />
        </label>
        <div className="grid gap-2 sm:grid-cols-2">
          <label className="block">{t("orchestration.debugLine")}
            <input data-testid="fleet-debug-line" className="taomni-input w-full" value={line} autoComplete="off"
              maxLength={3} inputMode="numeric" onChange={(e) => setLine(e.target.value)} />
          </label>
          <label className="block">{t("orchestration.debugVariable")}
            <input data-testid="fleet-debug-name" className="taomni-input w-full" value={name} spellCheck={false}
              autoComplete="off" maxLength={31} onChange={(e) => setName(e.target.value)} />
          </label>
        </div>
        {allowSteps && <label className="block">{t("orchestration.stepsCount")}
          <select className="taomni-input w-full" value={count} data-testid="fleet-debug-count"
            onChange={(event) => setCount(Number(event.target.value))}>
            {[1, 2, 3, 4].map((n) => <option key={n} value={n}>{n}</option>)}
          </select>
        </label>}
        {allowSteps && count > 1 && <p className="text-[var(--taomni-text-muted)]" data-testid="fleet-debug-limits">
          {t("orchestration.stepsLimits", { count, last: 127 - count })}
        </p>}
        {!!(path && line && name) && !usable && <p role="alert" data-testid="fleet-debug-invalid"
          className="text-ui-warning">{count > 1 ? t("orchestration.stepsInvalid", { last: 127 - count })
            : t("orchestration.debugInvalid")}</p>}
        <Button variant="primary" disabled={!!busy || !usable} data-testid="fleet-debug-review"
          onClick={() => void perform("inspect")}>{t(count > 1 ? "orchestration.stepsReview" : "orchestration.debugInspect")}</Button>
      </fieldset>}
      {target && offer && !expired && <fieldset className="space-y-2" disabled={!!busy} data-testid="fleet-debug-offer">
        <legend>{t("orchestration.debugReview")}</legend>
        <p>{t("orchestration.debugAudience", { agent: owner.agentId, run: owner.runId, task: owner.taskId,
          dispatch: owner.dispatchId ?? "" })}</p>
        <p className="break-all">{t("orchestration.debugFile", { path: target.source.relativePath,
          size: target.source.bytes, sha: target.source.sha256 })}</p>
        <p className="break-all">{t("orchestration.debugIdentity", { base: target.source.base, head: target.source.head,
          proof: target.targetDigest })}</p>
        {multiple ? <p data-testid="fleet-debug-lines">{t("orchestration.stepsTrace", {
          lines: target.stopLines?.join(" → ") ?? "", name: target.variable, count: target.localCount,
          time: new Date(offer.expiresAtMs).toLocaleTimeString(),
        })}</p> : <p>{t("orchestration.debugTrace", { line: target.line, next: target.nextLine, name: target.variable,
          count: target.localCount, time: new Date(offer.expiresAtMs).toLocaleTimeString() })}</p>}
        {disclosures.map((id, i) => (
          <label key={id} className="flex min-h-6 items-start gap-2">
            <input className="taomni-checkbox" type="checkbox" data-testid={"fleet-debug-" + id}
              checked={i < checks.length} disabled={!!busy || i > checks.length}
              onChange={(e) => setChecks(e.target.checked ? disclosures.slice(0, i + 1) : disclosures.slice(0, i))} />
            <span>{t((multiple ? batchActions : actions)[id], { name: target.variable, line: target.line,
              count: target.localCount, steps: target.stepCount ?? 1, stops: target.stopLines?.length ?? 2 })}
              {multiple && i > checks.length && <span className="block text-[var(--taomni-text-muted)]">
                {t("orchestration.stepsPrevious")}
              </span>}
            </span>
          </label>
        ))}
        {multiple && <label className="flex min-h-6 items-start gap-2">
          <input className="taomni-checkbox" type="checkbox" data-testid="fleet-debug-releaseAllSteps"
            checked={complete} disabled={!!busy || checks.length < disclosures.length}
            onChange={(event) => setChecks(event.target.checked ? [...seriesDisclosures] : [...disclosures])} />
          <span>{t("orchestration.stepsRelease", { agent: owner.agentId, dispatch: owner.dispatchId ?? "",
            lines: target.stopLines?.join(" → ") ?? "", name: target.variable })}
            {checks.length < disclosures.length && <span className="block text-[var(--taomni-text-muted)]">
              {t("orchestration.stepsPrevious")}
            </span>}
          </span>
        </label>}
        <div className="flex flex-wrap gap-2">
          <Button ref={dismiss} data-testid="fleet-debug-withdraw" disabled={!!busy} onClick={() => void perform("withdraw")}>
            {t("orchestration.debugDismiss")}
          </Button>
          <Button variant="danger" data-testid="fleet-debug-start" disabled={!!busy || !complete}
            onClick={() => void perform("start")}>{t(multiple ? "orchestration.stepsStart" : "orchestration.debugStart")}</Button>
        </div>
      </fieldset>}
      {busy && <p role="status">{t("orchestration.debugBusy")}</p>}
      {notice && <p role={notice === "discarded" ? "status" : "alert"} data-testid="fleet-debug-message">{t(messages[notice])}</p>}
      {sample && "view" in sample && <div role="status" data-testid="fleet-debug-stops">
        <p>{t("orchestration.stepsResult", { agent: owner.agentId, name: sample.variable,
          dispatch: owner.dispatchId ?? "" })}</p>
        <ol>{sample.stops.map(({ line, value }, step) => <li key={line}>
          {t(step ? "orchestration.stepsAfter" : "orchestration.stepsInitial", { step, line, value })}
        </li>)}</ol>
        <p>{t("orchestration.stepsCollect")}</p>
      </div>}
      {sample && !("view" in sample) && <p role="status" data-testid="fleet-debug-values">{t("orchestration.debugValues", {
        name: sample.variable, line: sample.line, before: sample.before, next: sample.nextLine, after: sample.after,
      })}</p>}
      {page && !offer && <div data-testid="fleet-debug-history">
        <p>{t("orchestration.debugHistory")}</p>
        {!page.items.length && <p>{t("orchestration.debugEmpty")}</p>}
        {live && !page.current && <p role="status">{t("orchestration.debugWait")}</p>}
        <ul>{page.items.map((row) => <li key={row.operationId} className="break-all">
          {t(row.state === "ready" && (late || page.current?.operationId !== row.operationId)
            ? "orchestration.debugHistoryOnly"
            : page.current?.operationId === row.operationId && page.current.view === "debugSteps"
            ? page.current.state === "ready" ? "orchestration.stepsReady" : "orchestration.stepsReading"
            : states[row.state])} · {row.operationId}
        </li>)}</ul>
      </div>}
    </section>
  );
}
