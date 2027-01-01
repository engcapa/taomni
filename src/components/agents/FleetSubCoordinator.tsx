import { useEffect, useId, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import { orchestrationRequest, type OrchestrationTask } from "../../lib/orchestration/ipc";
import {
  alternateOffer, coordinatorHistory, coordinatorParameters, coordinatorReceipt, subCoordinatorOffer, validCoordinatorTitle,
  type AlternateCoordinator, type CoordinatorBranch, type CoordinatorHistory, type SubCoordinator,
} from "../../lib/orchestration/subCoordinator";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { usd } from "./budgetPeriod";
import { useDeadline } from "./FleetApproval";
import {
  assignmentSlot, assignmentWrite, beginAssignment, finishAssignment, recheckAssignment, watchAssignments, type AssignmentWrite,
} from "./coordinatorSubmission";

type Fleet = ReturnType<typeof useOrchestrationStore.getState>;
type Vault = ReturnType<typeof useVaultStore.getState>;
type Props = { generation: string; task: OrchestrationTask; epoch: number };
const status = {
  created: "orchestration.subCreated",
  denied: "orchestration.subDenied",
  uncertain: "orchestration.subUnknown",
  sending: "orchestration.subSent",
  waiting: "orchestration.subWaiting",
} as const;

function unlocked(vault: Vault, epoch: number) {
  return !vault.requiresUnlock && vault.state !== "locked" && !vault.transitionPending && vault.securityEpoch === epoch;
}

function activeParent(fleet: Fleet, generation: string, parent: string) {
  if (!generation || fleet.generation !== generation || !fleet.connected || fleet.windowLabel !== "main"
    || !fleet.subscriptionId || fleet.page !== "feed" || fleet.selectedTaskId !== parent) return null;
  const parents = fleet.tasks.filter((task) => task.id === parent);
  const task = parents[0];
  if (!task || parents.length !== 1 || !task.activeDispatchId
    || fleet.tasks.some((row) => row.id !== parent && row.activeDispatchId === task.activeDispatchId)
    || fleet.approvals.some((row) => row.dispatchId === task.activeDispatchId && row.state === "open")
    || fleet.questions.some((row) => row.dispatchId === task.activeDispatchId && row.status === "open")
    || (task.agentId === "acp-v2" && (!fleet.acpV2Peer || fleet.acpV2Peer.isolation))) return null;
  const runs = fleet.runs.filter((row) => row.id === task.runId);
  if (runs.length !== 1 || runs[0].state !== "active") return null;
  return task;
}

function offer(fleet: Fleet, generation: string, parent: string) {
  return subCoordinatorOffer(activeParent(fleet, generation, parent) ?? undefined, fleet.capabilities);
}

function historyFor(fleet: Fleet, generation: string, parent: string) {
  return fleet.loading || fleet.error ? null
    : coordinatorHistory(activeParent(fleet, generation, parent) ?? undefined, fleet.capabilities);
}

export function FleetSubCoordinator({ generation, task, epoch }: Props) {
  const available = useVaultStore((s) => unlocked(s, epoch));
  const view = useOrchestrationStore((s) => offer(s, generation, task.id));
  const history = useOrchestrationStore((s) => historyFor(s, generation, task.id));
  const subscription = useOrchestrationStore((s) => s.subscriptionId);
  const capabilities = useOrchestrationStore((s) => s.capabilities);
  const peer = useOrchestrationStore((s) => task.agentId === "acp-v2" ? s.acpV2Peer?.peerRef : undefined);
  if (available && history && subscription && task.coordinatorHistory === history) {
    return <History key={JSON.stringify([generation, epoch, subscription, peer, history.parentTaskId, history.dispatchId])}
      view={history} generation={generation} epoch={epoch} peer={peer} subscription={subscription} />;
  }
  if (!available || !view || view !== (task.subCoordinator ?? task.additionalCoordinator)) return null;
  const alternate = alternateOffer(task, view, capabilities);
  return <Assignment alternate={alternate} key={JSON.stringify([generation, epoch, view, peer])}
    view={view} generation={generation} epoch={epoch} peer={peer} />;
}

function describeBranches(t: ReturnType<typeof useT>, siblings: CoordinatorBranch[], agent: string) {
  const state = (s: "ready" | "running") => t(s === "ready" ? "orchestration.branchReady" : "orchestration.branchLive");
  const mixed = siblings.some((item) => !!item.agentId);
  return siblings.map((row, index) => {
    const summary = t("orchestration.branchSummary", {
      index: index + 1, id: row.taskId,
      state: row.state === "completed"
        ? t("orchestration.branchClosed", { amount: usd(row.settledNano) }) : state(row.state),
      leaf: row.unusedAssignment ? t("orchestration.branchUnused")
        : !row.leaf ? t("orchestration.branchUnassigned")
        : row.leaf.state === "completed"
          ? t("orchestration.branchCompleted", { id: row.leaf.taskId, amount: usd(row.leaf.settledNano) })
          : t("orchestration.branchChild", { id: row.leaf.taskId, state: state(row.leaf.state) }),
    });
    return mixed ? [summary, t("orchestration.branchIdentity", { agent: row.agentId ?? agent })].join(" ") : summary;
  });
}

const historyReason = {
  budget: "orchestration.branchHistoryBudget",
  branchLimit: "orchestration.branchHistoryFull",
  coordinatorFirst: "orchestration.branchHistoryLate",
} as const;

function History({ generation, epoch, view, peer, subscription }: Omit<Props, "task"> & {
  view: CoordinatorHistory; peer?: string; subscription: string;
}) {
  const t = useT();
  const id = useId();
  const toggle = useRef<HTMLButtonElement>(null);
  const [expanded, setExpanded] = useState<CoordinatorHistory | null>(null);
  const open = expanded === view;
  const expired = useDeadline(view.expiresAtMs);

  function current() {
    const fleet = useOrchestrationStore.getState();
    return !document.hidden && unlocked(useVaultStore.getState(), epoch) && fleet.subscriptionId === subscription
      && (view.agentId !== "acp-v2" || fleet.acpV2Peer?.peerRef === peer)
      && historyFor(fleet, generation, view.parentTaskId) === view;
  }

  useLayoutEffect(() => {
    const observe = () => { if (!current()) setExpanded(null); };
    const off = useOrchestrationStore.subscribe(observe);
    const unwatch = useVaultStore.subscribe(observe);
    document.addEventListener("visibilitychange", observe);
    return () => {
      off();
      unwatch();
      document.removeEventListener("visibilitychange", observe);
    };
  }, [generation, epoch, view, peer, subscription]);

  if (expired) return null;
  return <section className="min-w-0 space-y-2 rounded border border-[var(--taomni-card-border)] p-3 text-sm text-[var(--taomni-text)] [overflow-wrap:anywhere]"
    onKeyDown={(e) => {
      if (open && e.key === "Escape") {
        e.stopPropagation();
        setExpanded(null);
        toggle.current?.focus({ preventScroll: true });
      }
    }}>
    <Button ref={toggle} variant="ghost" aria-expanded={open} aria-controls={open ? id : undefined}
      data-testid="fleet-sub-history-toggle" onClick={() => setExpanded(!open && current() ? view : null)}>
      {t(open ? "orchestration.branchHistoryHide" : "orchestration.branchHistoryShow", { count: view.branchCount })}
    </Button>
    {open && <div id={id} data-testid="fleet-sub-history" className="space-y-2">
      <p>{t("orchestration.branchHistoryScope")} {t(historyReason[view.reason])}</p>
      <p>{t("orchestration.branchHistoryOwner", {
        agent: view.agentId, task: view.parentTaskId, time: new Date(view.expiresAtMs).toLocaleString(),
      })} · {t("orchestration.subDispatch", { run: view.runId, dispatch: view.dispatchId, revision: view.revision })}</p>
      <p>{t("orchestration.subBudget", {
        turn: usd(view.turnNano), limit: usd(view.limitNano), committed: usd(view.committedNano),
      })}</p>
      <ol data-testid="fleet-sub-history-branches" className="space-y-2">
        {describeBranches(t, view.branches, view.agentId).map((line, index) => {
          const branch = view.branches[index];
          return <li key={branch.taskId}>{line}
            {branch.settlementOrder && <> {t(branch.settlementOrder === "coordinatorFirst"
              ? "orchestration.branchHistoryCoordinatorFirst" : "orchestration.branchHistoryChildFirst")}</>}
          </li>;
        })}
      </ol>
    </div>}
  </section>;
}

type AssignmentProps = Omit<Props, "task"> & { view: SubCoordinator; alternate: AlternateCoordinator | null; peer?: string };

function Assignment({ generation, view, epoch, peer, alternate }: AssignmentProps) {
  const t = useT();
  const [title, setTitle] = useState("");
  const [different, setDifferent] = useState(false);
  const [agentOk, setAgentOk] = useState(false);
  const [loginOk, setLoginOk] = useState(false);
  const choice = different && alternate ? alternate : undefined;
  const route = useRef<HTMLInputElement>(null);
  const agentConsent = useRef<HTMLInputElement>(null);
  const loginConsent = useRef<HTMLInputElement>(null);
  const original = JSON.stringify(view);
  const routeKey = JSON.stringify(choice);
  const slot = assignmentSlot(generation, view);
  const write = useSyncExternalStore(watchAssignments, () => assignmentWrite(slot.key));
  const [reviewed, setReviewed] = useState(false);
  const [settledOk, setSettledOk] = useState(false);
  const settledConsent = useRef<HTMLInputElement>(null);
  const [closedOk, setClosedOk] = useState(false);
  const closedConsent = useRef<HTMLInputElement>(null);
  const [unusedOk, setUnusedOk] = useState(false);
  const unusedConsent = useRef<HTMLInputElement>(null);
  const [agreed, setAgreed] = useState(false);
  const [local, setResult] = useState<keyof typeof status>();
  const result = !write ? local : !write.pending ? "uncertain" : local === "sending" ? "sending" : "waiting";
  const loading = useOrchestrationStore((s) => s.loading);
  const expired = useDeadline(view.expiresAtMs);
  const input = useRef<HTMLInputElement>(null);
  const rosterConsent = useRef<HTMLInputElement>(null);
  const consent = useRef<HTMLInputElement>(null);
  const review = useRef<HTMLButtonElement>(null);
  const dialog = useRef<AbortController | null>(null);
  const sent = useRef(false);
  const sequence = useRef(0);
  const revision = useRef(0);
  const rendered = revision.current;
  const valid = validCoordinatorTitle(title);
  const turn = usd(view.turnNano);
  const limit = usd(view.limitNano);
  const dispatch = t("orchestration.subDispatch", { run: view.runId, dispatch: view.dispatchId, revision: view.revision });
  const siblings = view.siblings;
  const settled = siblings?.some((row) => row.state === "completed" || row.leaf?.state === "completed");
  const settlement = settled && t("orchestration.branchCharges");
  const closed = siblings?.some((row) => row.state === "completed" && !!row.leaf);
  const unused = siblings?.some((row) => row.unusedAssignment);
  const unusedReview = unused && t("orchestration.branchUnusedReview");
  const closure = closed && t("orchestration.branchRetired");
  const needsReview = (!!siblings && !reviewed) || (settled && !settledOk) || (closed && !closedOk)
    || (unused && !unusedOk) || (different && (!choice || !agentOk || !loginOk));
  const target = choice?.targetAgentId ?? view.agentId;
  const routeInfo = choice && t("orchestration.branchRoute", { source: view.agentId, target });
  const loginInfo = choice && t(choice.signedLogin ? "orchestration.branchSigned" : "orchestration.branchUnsigned", { agent: target });
  const branches = siblings && describeBranches(t, siblings, view.agentId);
  const capacity = siblings && t("orchestration.branchRoom", {
    count: siblings.length,
    amount: usd((BigInt(view.turnNano) * BigInt(2 + siblings.filter((row) => !row.leaf && !row.unusedAssignment).length)).toString()),
  });

  function current(id: number) {
    const fleet = useOrchestrationStore.getState();
    const task = fleet.tasks.find((row) => row.id === view.parentTaskId);
    const offerNow = offer(fleet, generation, view.parentTaskId);
    const next = task && offerNow && alternateOffer(task, offerNow, fleet.capabilities);
    return sequence.current === id && !document.hidden && unlocked(useVaultStore.getState(), epoch)
      && (view.agentId !== "acp-v2" || fleet.acpV2Peer?.peerRef === peer)
      && JSON.stringify(offerNow) === original && JSON.stringify(view) === original
      && (!different || (!!choice && JSON.stringify(next) === routeKey && JSON.stringify(choice) === routeKey));
  }

  function clearConsent() {
    setAgentOk(false);
    setLoginOk(false);
    setAgreed(false);
    setReviewed(false);
    setSettledOk(false);
    setClosedOk(false);
    setUnusedOk(false);
  }

  function withdraw() {
    revision.current++;
    dialog.current?.abort();
    dialog.current = null;
    if (!sent.current) sequence.current++;
  }

  function reset() {
    withdraw();
    setTitle("");
    setDifferent(false);
    clearConsent();
  }

  useLayoutEffect(() => {
    // A same-owner refresh can renew the subscription. A gap in authority
    // invalidates the original consent even if React batches its restoration.
    const observe = () => {
      if (current(sequence.current)) return;
      sent.current = false;
      setResult(undefined);
      reset();
    };
    const off = useOrchestrationStore.subscribe(observe);
    const unwatch = useVaultStore.subscribe(observe);
    document.addEventListener("visibilitychange", observe);
    return () => {
      sequence.current++;
      dialog.current?.abort();
      off();
      unwatch();
      document.removeEventListener("visibilitychange", observe);
    };
  }, [generation, epoch, peer, original, different, routeKey]);

  useLayoutEffect(() => {
    if (write && !sent.current) reset();
  }, [write]);

  useEffect(() => {
    if (expired) reset();
  }, [expired]);

  async function confirm() {
    if (rendered !== revision.current || !valid || !agreed || needsReview || loading || expired || sent.current || dialog.current
      || assignmentWrite(slot.key) || !current(sequence.current)) return;
    const id = ++sequence.current;
    const controller = new AbortController();
    dialog.current = controller;
    let timer: number | undefined;
    let submitted: AssignmentWrite | undefined;
    let acknowledged = false;
    try {
      const label = t("orchestration.subConfirm");
      const question = t("orchestration.subQuestion", { task: view.parentTaskId, agent: target, title, turn, limit });
      const accepted = await confirmAppDialog({
        title: label, confirmLabel: label, danger: true, signal: controller.signal,
        message: [question, dispatch, routeInfo, loginInfo, capacity, ...(branches ?? []), settlement, closure, unusedReview].filter(Boolean).join("\n"),
      });
      if (!accepted || controller.signal.aborted || !current(id) || document.hidden
        || useOrchestrationStore.getState().loading || input.current?.value !== title || !consent.current?.checked
        || (siblings && !rosterConsent.current?.checked)
        || (settled && !settledConsent.current?.checked)
        || (closed && !closedConsent.current?.checked)
        || (unused && !unusedConsent.current?.checked)
        || different !== !!route.current?.checked
        || (choice && (!agentConsent.current?.checked || !loginConsent.current?.checked))) return;
      const requestId = "task-create-" + crypto.randomUUID();
      const existing = new Set(useOrchestrationStore.getState().tasks.map((task) => task.id));
      submitted = beginAssignment(slot);
      if (!submitted) return;
      sent.current = true;
      setTitle("");
      clearConsent();
      setResult("sending");
      timer = window.setTimeout(() => {
        if (!current(id)) return;
        sequence.current++;
        setResult("uncertain");
      }, 15_000);
      const response = await orchestrationRequest("task.create", coordinatorParameters(view, title, choice), requestId);
      if (!current(id)) return;
      const outcome = coordinatorReceipt(response, requestId, view.parentTaskId, siblings, existing);
      acknowledged = outcome !== "uncertain";
      setResult(outcome);
      if (outcome === "created") void useOrchestrationStore.getState().refresh();
    } catch {
      if (current(id)) setResult("uncertain");
    } finally {
      window.clearTimeout(timer);
      if (submitted) finishAssignment(submitted, acknowledged);
      if (dialog.current === controller) dialog.current = null;
      if (current(id) && !sent.current && !document.hidden) review.current?.focus({ preventScroll: true });
    }
  }

  async function reload() {
    const before = useOrchestrationStore.getState();
    const id = sequence.current;
    if (before.loading || document.hidden || write?.pending || assignmentWrite(slot.key) !== write) return;
    await before.refresh();
    const state = useOrchestrationStore.getState();
    if (state.loading || state.tasks === before.tasks || document.hidden || !unlocked(useVaultStore.getState(), epoch)
      || !offer(state, generation, view.parentTaskId)) return;
    if (write) recheckAssignment(write);
    if (current(id)) {
      sent.current = false;
      setResult(undefined);
      reset();
    }
  }

  return <fieldset data-testid="fleet-sub" aria-busy={!!write?.pending} onChangeCapture={withdraw}
    className="min-w-0 space-y-2 rounded border border-[var(--taomni-card-border)] p-3 text-sm text-[var(--taomni-text)] [overflow-wrap:anywhere]">
    <legend className="font-medium">{t(siblings ? "orchestration.branchAdd" : "orchestration.subLead")}</legend>
    {expired || result ? <>
      <p role="status" data-testid="fleet-sub-status">
        {t(result === "sending" && expired ? status.uncertain : result ? status[result] : "orchestration.subExpired")}
        {result === "waiting" && local === "uncertain" && <> {t(status.uncertain)}</>}
      </p>
      {!write?.pending && <Button data-testid="fleet-sub-reload" disabled={loading}
        onClick={() => void reload()}>{t("orchestration.subReload")}</Button>}
    </> : <>
      <p data-testid="fleet-sub-source">{t("orchestration.subOwner", {
        agent: view.agentId, task: view.parentTaskId, time: new Date(view.expiresAtMs).toLocaleString(),
      })} · {dispatch}</p>
      <p data-testid="fleet-sub-scope">{t("orchestration.subScope")}</p>
      <p data-testid="fleet-sub-budget">{t("orchestration.subBudget", { limit, turn, committed: usd(view.committedNano) })}</p>
      {branches && <>
        <p data-testid="fleet-sub-room">{capacity}</p>
        <ol data-testid="fleet-sub-branches" className="space-y-1">
          {branches.map((line) => <li key={line}>{line}</li>)}
        </ol>
      </>}
      {alternate && <label className="flex min-h-6 items-center gap-2">
        <input ref={route} type="checkbox" className="taomni-checkbox" data-testid="fleet-sub-alternate"
          checked={different} disabled={loading} onChange={(e) => { reset(); setDifferent(e.target.checked); }} />
        {t("orchestration.branchAlternate", { source: view.agentId, target: alternate.targetAgentId })}
      </label>}
      {choice && <>
        <p data-testid="fleet-sub-route">{routeInfo}</p>
        <p data-testid="fleet-sub-login">{loginInfo}</p>
      </>}
      <label className="block space-y-1">
        {t("orchestration.subPrompt")}
        <input ref={input} className="taomni-input w-full" data-testid="fleet-sub-title"
          autoComplete="off" spellCheck={false} value={title} maxLength={513} aria-invalid={!!title && !valid}
          onChange={(e) => { setTitle(e.target.value); clearConsent(); }} />
      </label>
      {title && !valid
        ? <p role="alert" data-testid="fleet-sub-invalid">{t("orchestration.subInvalid")}</p>
        : <p className="text-[var(--taomni-text-muted)]">{t("orchestration.subHint")}</p>}
      {choice && <>
        <label className="flex min-h-6 items-center gap-2">
          <input ref={agentConsent} className="taomni-checkbox" type="checkbox" data-testid="fleet-sub-allow-agent"
            disabled={!valid || loading} checked={agentOk} onChange={(e) => setAgentOk(e.target.checked)} />
          {t("orchestration.branchAllow", { agent: target })}
        </label>
        <label className="flex min-h-6 items-center gap-2">
          <input ref={loginConsent} className="taomni-checkbox" type="checkbox" data-testid="fleet-sub-allow-login"
            disabled={!valid || loading} checked={loginOk} onChange={(e) => setLoginOk(e.target.checked)} />
          {t("orchestration.branchLogin", { agent: target })}
        </label>
      </>}
      {settled && <label className="flex min-h-6 items-center gap-2">
        <input ref={settledConsent} className="taomni-checkbox" type="checkbox" data-testid="fleet-sub-checked-settlements"
          disabled={!valid || loading} checked={settledOk} onChange={(e) => setSettledOk(e.target.checked)} />
        {settlement}
      </label>}
      {closed && <label className="flex min-h-6 items-center gap-2">
        <input ref={closedConsent} className="taomni-checkbox" type="checkbox" data-testid="fleet-sub-checked-closed"
          disabled={!valid || loading} checked={closedOk} onChange={(e) => setClosedOk(e.target.checked)} />
        {closure}
      </label>}
      {unused && <label className="flex min-h-6 items-center gap-2">
        <input ref={unusedConsent} className="taomni-checkbox" type="checkbox" data-testid="fleet-sub-checked-unused"
          disabled={!valid || loading} checked={unusedOk} onChange={(e) => setUnusedOk(e.target.checked)} />
        {unusedReview}
      </label>}
      {branches && <label className="flex min-h-6 items-center gap-2">
        <input ref={rosterConsent} className="taomni-checkbox" type="checkbox" data-testid="fleet-sub-checked-branches"
          disabled={!valid || loading} checked={reviewed} onChange={(e) => setReviewed(e.target.checked)} />
        {t("orchestration.branchAgree")}
      </label>}
      <label className="flex min-h-6 items-center gap-2">
        <input ref={consent} className="taomni-checkbox" type="checkbox" data-testid="fleet-sub-agree"
          disabled={!valid || loading} checked={agreed} onChange={(e) => setAgreed(e.target.checked)} />
        {t("orchestration.subAgree")}
      </label>
      <div className="flex flex-wrap gap-2">
        <Button ref={review} data-testid="fleet-sub-review" disabled={!valid || !agreed || needsReview || loading}
          onClick={() => void confirm()}>{t("orchestration.subReview")}</Button>
        <Button variant="ghost" data-testid="fleet-sub-clear" disabled={!title && !agreed && !different}
          onClick={() => { reset(); input.current?.focus(); }}>{t("orchestration.subCancel")}</Button>
      </div>
    </>}
  </fieldset>;
}
