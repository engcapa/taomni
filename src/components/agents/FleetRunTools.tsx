import { useSubscriptionBoundary } from "./FleetSubscriptionBoundary";
import { FleetHistorySearch } from "./FleetHistorySearch";
import { captureError } from "../../lib/orchestration/checkpoint";
import { useVaultStore } from "../../stores/vaultStore";
import { checkpointTaskOwner } from "../../stores/checkpointOwner";
import { useObservedOwner } from "./useObservedOwner";
import { FleetCheckpoint } from "./FleetCheckpoint";
import { nanoUsd } from "../../lib/orchestration/nanoUsd";
import { FleetBudgetHistory } from "./FleetBudgetHistory";
import { useEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { FleetMobileOffer } from "./FleetMobileOffer";
import { orchestrationRequest, type OrchestrationRun, type OrchestrationTask } from "../../lib/orchestration/ipc";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";
import { FleetIndependentPeriods, type IndependentDestination } from "./FleetIndependentPeriods";
import { useIndependentOwner } from "./useIndependentOwner";
import { useCompositeOwner } from "./useCompositeOwner";
import { FleetCompositeBudget } from "./FleetCompositeBudget";
import { FleetDocxRead } from "./FleetDocxRead";
import { FleetPrChecks, usePrInputs } from "./FleetPrChecks";
import { FleetBranchList } from "./FleetBranchList";
import { FleetDirectory } from "./FleetDirectory";
import { FleetFileStat } from "./FleetFileStat";
import { type EarlierHistory, completeBudgetPeriod, matchingRenewal, readableBudget, usd, type Budget } from "./budgetPeriod";

type Props = { run: OrchestrationRun; task: OrchestrationTask; onClose: () => void };
type Delivery = { id: string; preview: { title: string; step: string; head: string; tree: string;
  root: string; base: string; branch: string; baseOid: string; repoId: string; files: string[] } };
type Preview = { headOid: string; branch: string; changedFiles: string[]; steps: { step: string }[] };
type BranchRef = { runId: string; taskId: string; dispatchId: string; branch: string; headOid: string; baseCommit: string };
type GrantStatus = { key: string; state: "checking" | "pending" | "empty" | "unknown" };

export { nanoUsd };

const field = "w-full rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] p-2 text-[var(--taomni-text)]";
export function FleetRunTools({ run, task, onClose }: Props) {
  const t = useT();
  const { generation, subscriptionId, connected, tasks, windowLabel, refresh, capabilities } = useOrchestrationStore();
  const [amount, setAmount] = useState("");
  const [turn, setTurn] = useState("");
  const [turnMode, setTurnMode] = useState("strict");
  const [budgetTarget, setBudgetTarget] = useState<"run" | "trigger" | "composite">("run");
  const [selection, setSelection] = useState<{ context: string; key: string; independent?: IndependentDestination }>();
  const accountHeading = useRef<HTMLParagraphElement>(null);
  const readLimit = useRef<HTMLButtonElement>(null);
  const runTarget = useRef<HTMLSelectElement>(null);
  const [budgetSnapshot, setBudgetSnapshot] = useState<{ key: string; budget: Budget }>();
  const [budgetReset, setBudgetReset] = useState("");
  const [renewConfirmed, setRenewConfirmed] = useState(false);
  const [session, setSession] = useState("");
  const [grant, setGrant] = useState<GrantStatus>();
  const [grantRefresh, setGrantRefresh] = useState(0);
  const grantLookup = useRef(0);
  const [delivery, setDelivery] = useState<Delivery>();
  const [deliveryTitle, setDeliveryTitle] = useState("");
  const title = deliveryTitle.trim();
  const invalidTitle = !title || new TextEncoder().encode(title).length > 240;
  const [models, setModels] = useState("");
  const [preview, setPreview] = useState<Preview>();
  const epoch = useVaultStore((s) => s.securityEpoch);
  const locked = useVaultStore((s) => s.requiresUnlock || s.transitionPending || s.state === "locked");
  const [repoId, setRepoId] = useState("");
  const [number, setNumber] = useState("");
  const pr = usePrInputs(repoId, number);
  const [schedule, setSchedule] = useState("");
  const [message, setMessage] = useState("");
  const [messageScope, setMessageScope] = useState<string>();
  const [error, setError] = useState("");
  const checkpoint = useObservedOwner(task.id, checkpointTaskOwner);
  const checkpointScope = checkpoint.binding ? "checkpoint-" + checkpoint.binding : undefined;
  const withdrawn = messageScope?.startsWith("checkpoint-") && messageScope !== checkpointScope;
  useEffect(() => {
    if (withdrawn) {
      setMessage("");
      setMessageScope(undefined);
      setError("");
    }
  }, [withdrawn]);
  const [busy, setBusy] = useState(false);
  const pending = useRef(false);
  const mounted = useRef(false);
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  const { id: runId, projectId: repoRoot, baseRef, objective } = run;
  const trigger = "cron-" + runId;
  const triggerScope = "trigger:" + trigger;
  const composite = budgetTarget === "composite";
  const policy = useCompositeOwner(generation, runId, task.id, () => {
    if (!composite) return;
    setSelection(undefined);
    setBudgetTarget("run");
    setBudgetSnapshot(undefined);
    setAmount("");
    setTurn("");
    setBudgetReset("");
    setRenewConfirmed(false);
    setMessage("");
    setError("");
  });
  const allowComposite = policy.allowed && run.state === "active";
  const context = JSON.stringify([generation, runId, run.state, windowLabel, connected, policy.revision]);
  const funding = useIndependentOwner(policy);
  const bound = selection?.independent;
  const routeActive = !bound || bound.ownerKey === funding?.key;
  const selected = selection?.context === context && allowComposite && connected && routeActive ? selection.key : "";
  const independent = selected && composite ? bound : undefined;
  useEffect(() => {
    if (bound && !independent) {
      setSelection(undefined);
      setBudgetTarget("run");
      setAmount("");
      setTurn("");
      setBudgetReset("");
      setRenewConfirmed(false);
    }
  }, [bound, independent]);
  useEffect(() => { setSelection(undefined); }, [context]);
  const scopeKey = composite ? selected : budgetTarget === "trigger" ? triggerScope : "run:" + runId;
  const limitNano = nanoUsd(amount);
  const turnNano = nanoUsd(turn);
  const budgetKey = JSON.stringify([generation, runId, run.state, scopeKey, windowLabel, connected, epoch, locked,
    composite ? policy.revision : null]);
  const currentBudgetKey = useRef(budgetKey);
  currentBudgetKey.current = budgetKey;
  const observedBudget = budgetSnapshot?.key === budgetKey ? budgetSnapshot.budget : undefined;
  const oldReset = observedBudget?.resetAtMs;
  const expiredBudget = typeof oldReset === "number" && oldReset <= Date.now();
  const fixedBoundary = typeof oldReset === "number" && !expiredBudget;
  const restrictedActive = fixedBoundary && !!observedBudget?.restrictedFunding;
  const canEditPeriod = !locked && windowLabel === "main" && (budgetTarget === "trigger" || run.state === "active");
  const renewalKnown = !!observedBudget && completeBudgetPeriod(observedBudget, scopeKey);
  const boundary = useSubscriptionBoundary({
    runId: run.state === "active" ? runId : "", generation, epoch, onChange: () => setRenewConfirmed(false),
    limitNano, manualEnd: budgetReset ? Date.parse(budgetReset) : NaN,
    trigger: budgetTarget === "trigger" ? { id: trigger, kind: "cron", projectId: repoRoot } : undefined,
    budget: canEditPeriod && connected && renewalKnown && expiredBudget ? observedBudget : undefined,
  });
  const nextReset = boundary.end ?? (budgetReset ? Date.parse(budgetReset) : NaN);
  const validNextReset = Number.isSafeInteger(nextReset) && nextReset > Date.now()
    && nextReset <= 8_640_000_000_000_000;
  const carry = renewalKnown && expiredBudget && !!observedBudget.carryReview;
  const accountDecision = boundary.decision && "accountConsents" in boundary.decision ? boundary.decision : undefined;
  const independentApproved = !independent || (observedBudget?.renewalReview === independent.route.renewalReview
    && observedBudget.resetAtMs === independent.route.resetAtMs && independent.route.scopeKey === scopeKey
    && !carry && nextReset <= independent.route.endMs && accountDecision?.accountScope === true
    && !accountDecision.allRuns && accountDecision.accountConsents.length === 1
    && accountDecision.accountConsents[0].accountAlias === independent.route.accountAlias);
  const renewalBlocked = !renewalKnown ? "orchestration.budgetStatusRequired"
    : boundary.busy ? "orchestration.periodChecking" : boundary.expired ? "orchestration.periodFailed"
    : boundary.localPending ? "orchestration.localPeriodPending"
    : boundary.pending ? "orchestration.periodSourcesPending"
    : !carry && observedBudget.actorRecoveryRequired ? "orchestration.budgetActorRecoveryRequired"
      : !carry && (observedBudget.previousPeriodUnresolved || observedBudget.reservedNano !== "0" || observedBudget.unknownNano !== "0")
      ? "orchestration.budgetPreviousPeriodUnresolved"
      : !validNextReset || typeof oldReset !== "number" || nextReset <= oldReset ? "orchestration.budgetRenewalDateRequired"
      : !limitNano ? "orchestration.budgetRenewalLimitRequired"
      : !independentApproved ? "orchestration.independentNewApproval" : undefined;
  useEffect(() => {
    setBudgetSnapshot(independent ? { key: budgetKey, budget: independent.budget } : undefined);
    setBudgetReset("");
    setRenewConfirmed(false);
    if (independent) accountHeading.current?.focus();
  }, [budgetKey, independent]);
  const modelIds = models.split("\n").map((s) => s.trim()).filter(Boolean);
  const validModels = (modelIds.length === 2 || modelIds.length === 3)
    && new Set(modelIds.map((id) => id.toLowerCase())).size === modelIds.length;
  const grantTarget = { targetSessionId: session.trim(), grantDispatchId: task.activeDispatchId,
    grantRunId: runId, humanConfirmed: true };
  const grantKey = JSON.stringify([generation, runId, task.activeDispatchId, session.trim()]);
  const branchKey = JSON.stringify([generation, runId, run.state, task.id, task.activeDispatchId, task.dispatchState]);
  const canGrant = task.requestedScope?.includes("redis.info_readonly");
  useEffect(() => {
    const lookup = ++grantLookup.current;
    if (windowLabel !== "main" || !connected || !task.activeDispatchId || task.dispatchState !== "active" || !session.trim()) {
      setGrant(undefined);
      return;
    }
    setGrant({ key: grantKey, state: "checking" });
    const applyStatus = (state: GrantStatus["state"]) => {
      if (grantLookup.current === lookup && mounted.current) setGrant({ key: grantKey, state });
    };
    void orchestrationRequest<{ pending: boolean; expiresAtMs?: number }>("domain.execute", {
      action: "session.grant.status", targetSessionId: session.trim(), grantDispatchId: task.activeDispatchId,
      grantRunId: runId, humanConfirmed: true,
    }).then((response) => {
      applyStatus(response.ok && typeof response.result?.pending === "boolean"
        ? response.result.pending ? "pending" : "empty" : "unknown");
    }).catch(() => applyStatus("unknown"));
    return () => { if (grantLookup.current === lookup) grantLookup.current += 1; };
  }, [windowLabel, connected, generation, runId, task.activeDispatchId, task.dispatchState, session, grantKey, grantRefresh]);
  const grantState = grant?.key === grantKey ? grant.state : undefined;
  const grantPending = grantState === "pending";
  const grantStatusUnknown = grantState === "unknown";
  const prKey = repoId + "#" + number;
  const cronBudgetValid = !!turnNano && (!limitNano || BigInt(turnNano) <= BigInt(limitNano));
  const group = tasks.filter((row) => row.runId === runId);
  const ready = !task.planOnly && run.leadAgent !== "Taomni Built-in";
  const submit = async <T,>(command: string, params: Record<string, unknown>, format: (data: T) => string,
    stillCurrent: () => boolean = () => true) => {
    const gitCheckpoint = command === "checkpoint.capture" || command === "checkpoint.restore";
    const funded = composite && command.startsWith("budget.");
    if (pending.current || !connected || ((gitCheckpoint || funded) && !stillCurrent())) return;
    pending.current = true;
    setBusy(true);
    if (command !== "budget.status" && command !== "budget.set") {
      setBudgetSnapshot(undefined);
      setRenewConfirmed(false);
    }
    setMessage("");
    setMessageScope(gitCheckpoint ? checkpointScope : undefined);
    setError("");
    try {
      const reference = gitCheckpoint ? "checkpoint-" + crypto.randomUUID() : funded ? "budget-" + crypto.randomUUID() : undefined;
      const response = await orchestrationRequest<T>(command, params, reference);
      if (!mounted.current || generation !== useOrchestrationStore.getState().generation || !stillCurrent()) return;
      if (reference && response.requestId !== reference) throw new Error("Unconfirmed request");
      if (gitCheckpoint && (typeof response.ok !== "boolean" || (response.ok ? !!response.error : response.result != null))) {
        throw new Error("Conflicting checkpoint receipt");
      }
      if (!response.ok || !response.result) {
        const key = response.error?.messageKey;
        if (params.historyBeforeMs !== undefined) {
          invalidateBudget();
          setError(t("orchestration.historyChanged"));
          return;
        }
        setError(gitCheckpoint ? t(captureError(key))
          : key === "orch.error.deliveryChanged" ? t("orchestration.deliveryChanged")
          : key === "orch.error.deliveryUnconfirmed" ? t("orchestration.deliveryUnknown")
          : key === "orch.error.deliveryUnavailable" ? t("orchestration.deliveryUnavailable")
          : key === "orch.error.budgetClosingChanged" ? t("orchestration.budgetClosingChanged")
          : key === "orch.error.budgetFundingRestricted" ? t("orchestration.limitedBlocked")
          : key === "orch.error.budgetResetRequired" ? t("orchestration.budgetResetRequired")
          : key === "orch.error.budgetPreviousPeriodUnresolved" ? t("orchestration.budgetPreviousPeriodUnresolved")
          : key === "orch.error.budgetActorRecoveryRequired" ? t("orchestration.budgetActorRecoveryRequired")
          : params.action === "git.branch" && (key === "orch.error.branchIdentityChanged" || key === "orch.error.worktreeNotBound")
            ? t("orchestration.branchReadChanged")
          : params.action === "git.branch" && key === "orch.error.branchReadUnsupported" ? t("orchestration.branchReadUnsupported")
          : key === "orch.error.handoverStale" ? t("orchestration.phoneChanged")
          : key ?? t("orchestration.readFailure"));
        return;
      }
      setMessage(format(response.result));
      if (command.startsWith("race.") || command === "handover.decide") await refresh();
    } catch {
      if (mounted.current && stillCurrent()) {
        if (params.historyBeforeMs !== undefined) {
          invalidateBudget();
          setError(t("orchestration.historyChanged"));
          return;
        }
        setError(t(command === "handover.decide" ? "orchestration.phoneChanged" : gitCheckpoint ? "orchestration.checkpointUnknown" : command === "budget.set" && params.renewExpectedResetAtMs !== undefined
          ? "orchestration.budgetRenewalUnconfirmed" : "orchestration.readFailure"));
      }
    } finally {
      pending.current = false;
      if (mounted.current) setBusy(false);
    }
  };
  const receipt = (id: string) => t("orchestration.receipt", { id });
  const invalidateBudget = () => { setBudgetSnapshot(undefined); setRenewConfirmed(false); };
  const choosePolicy = (key: string, independent?: IndependentDestination) => {
    if (key && !policy.current()) return;
    setSelection({ context, key, independent });
    setAmount("");
    setTurn("");
    setBudgetReset("");
    invalidateBudget();
  };
  const currentBudget = () => currentBudgetKey.current === budgetKey && useVaultStore.getState().securityEpoch === epoch
    && (!composite || policy.current()) && (!bound || (routeActive && !!funding?.current()));
  const readBudget = () => {
    if (!scopeKey || pending.current || !currentBudget()) return;
    invalidateBudget();
    void submit<Budget>("budget.status", { scopeKey }, (r) => {
      if (!readableBudget(r, scopeKey)) throw new Error("Invalid budget status");
      if (r.scopeKey === scopeKey) setBudgetSnapshot({ key: budgetKey, budget: r });
      if (typeof r.resetAtMs === "number" && r.resetAtMs > Date.now()) setBudgetReset("");
      setMessageScope(budgetKey);
      return t("orchestration.balance", { limit: usd(r.limitNano), spent: usd(r.settledNano),
        reserved: usd(r.reservedNano), unknown: usd(r.unknownNano) }) + (r.resetAtMs != null
          ? " · " + t("orchestration.budgetResetAt", { time: new Date(r.resetAtMs).toLocaleString() }) : "")
        + (r.blockReason ? " · " + t(r.blockReason === "orch.error.strictBudgetUnbounded" ? "orchestration.unbounded"
          : r.blockReason === "orch.error.providerLimited" ? "orchestration.providerLimited"
          : r.blockReason === "orch.error.budgetFundingRestricted" ? "orchestration.limitedBlocked"
          : r.blockReason === "orch.error.budgetResetRequired" ? "orchestration.budgetResetRequired"
          : r.blockReason === "orch.error.budgetPreviousPeriodUnresolved" ? "orchestration.budgetPreviousPeriodUnresolved"
          : r.blockReason === "orch.error.budgetActorRecoveryRequired" ? "orchestration.budgetActorRecoveryRequired" : "orchestration.overLimit") : "");
    }, currentBudget);
  };
  const renewBudget = () => {
    if (independent && independent.route.endMs <= Date.now()) return;
    if (!currentBudget() || pending.current || !canEditPeriod || !expiredBudget || renewalBlocked || !renewConfirmed
      || !observedBudget || typeof oldReset !== "number" || nextReset <= Date.now()) return;
    // Hand the active ticket to budget.set before resetting the form.
    if (boundary.decision) boundary.submitted();
    invalidateBudget();
    void submit<Budget>("budget.set", { scopeKey, limitNano, resetAtMs: nextReset, renewExpectedResetAtMs: oldReset,
      renewalReview: observedBudget.renewalReview, ...(carry ? { carryReview: observedBudget.carryReview } : {}),
      ...(boundary.decision ? { subscriptionBoundary: boundary.decision } : {}),
      ...(composite ? { inheritComposite: true } : {}) }, (r) => {
      if (!matchingRenewal(r, scopeKey, observedBudget, nextReset, limitNano)
        || !boundary.acknowledged(r)) {
        throw new Error("Invalid budget renewal receipt");
      }
      setBudgetSnapshot({ key: budgetKey, budget: r });
      setBudgetReset("");
      setMessageScope(budgetKey);
      return t(carry ? "orchestration.budgetCarried" : "orchestration.budgetRenewed");
    }, currentBudget);
  };
  const review = (step: string) => submit<Delivery>("pr.delivery", {
    mode: "preview", step, runId, title: step === "push" ? "push" : title, repoId,
  }, (r) => { setDelivery(r); return receipt(r.id); });
  const apply = (mode: "approve" | "reconcile") =>
    submit<{ head: string; url?: string; number?: number }>("pr.delivery", { mode, runId, ...delivery },
      (r) => {
        setDelivery(undefined);
        setPreview(undefined);
        if (r.number) setNumber(String(r.number));
        return receipt(r.url ?? r.head);
      });
  const watch = (mode: "start" | "pause" | "resume") => submit<{ prKey: string }>("pr.watch", {
    mode, prKey, runId, taskId: task.id, repoId, prNumber: Number(number), headOid: preview?.headOid, baseRef,
  }, (r) => receipt(r.prKey));
  return <Modal title={t("orchestration.runTools")} testId="fleet-tools-modal"
    initialFocus='[data-testid="fleet-limit"]' onCancel={() => { if (!busy) onClose(); }}
    closeLabel={t("orchestration.settingsClose")}
    footer={<Button data-testid="fleet-tools-close" disabled={busy} onClick={onClose}>{t("orchestration.settingsClose")}</Button>}>
    <div className="space-y-3 break-words text-xs text-[var(--taomni-text)]">
      <p>{objective}</p>
      <p>{t("orchestration.projectRoot")} · {repoRoot} · {baseRef}</p>
      <fieldset className="space-y-3" disabled={busy || !connected}
        onKeyDown={(event) => {
          // Holding Escape while leaving a nested budget editor must
          // not dismiss Run Tools after focus returns to its opener.
          if (event.key === "Escape" && event.repeat && !event.nativeEvent.isComposing && event.keyCode !== 229) {
            event.preventDefault();
            event.stopPropagation();
          }
        }}>
        <label className="block">{t("orchestration.budgetTarget")}
          <select ref={runTarget} className="taomni-input w-full" data-testid="fleet-budget-target" value={budgetTarget}
            onChange={(e) => { setBudgetTarget(e.target.value === "composite" ? "composite" : e.target.value === "trigger" ? "trigger" : "run"); choosePolicy(""); }}>
            <option value="run">{t("orchestration.budgetTargetRun")}</option>
            <option value="trigger">{t("orchestration.budgetTargetCron")}</option>
            {(allowComposite || composite) && <option value="composite" disabled={!allowComposite}>{t("orchestration.compositePolicy")}</option>}
          </select>
        </label>
        {independent && <div className="space-y-2">
          <p tabIndex={-1} ref={accountHeading} data-testid="fleet-independent-destination">
            {t(fixedBoundary ? "orchestration.independentSaved" : "orchestration.independentDestination", {
              provider: independent.route.provider,
              account: independent.route.accountAlias, until: new Date(fixedBoundary ? oldReset : independent.route.endMs).toISOString() })}
          </p>
          <p data-testid="fleet-independent-warning">{t("orchestration.independentRunLimit")}</p>
          <Button data-testid="fleet-independent-return" onClick={() => {
            setBudgetTarget("run");
            choosePolicy("");
            runTarget.current?.focus();
          }}>{t("orchestration.independentReturn")}</Button>
        </div>}
        {composite && allowComposite && connected && !bound && <FleetCompositeBudget key={context}
          runId={runId} selected={selected} onSelect={choosePolicy} owned={policy.current} />}
        <label className="block">{t("orchestration.limitUsd")}
          <input className={field} data-testid="fleet-limit" inputMode="decimal" value={restrictedActive ? usd(observedBudget.limitNano) : amount} disabled={restrictedActive}
            onChange={(e) => { setAmount(e.target.value); setRenewConfirmed(false); }} />
        </label>
        <label className="block">{t("orchestration.turnUsd")}
          <input className={field} data-testid="fleet-turn-limit" value={turn} inputMode="decimal" disabled={composite || expiredBudget || restrictedActive}
            onChange={(e) => { setTurn(e.target.value); setRenewConfirmed(false); }} />
        </label>
        <select className="taomni-input w-full" aria-label={t("orchestration.turnUsd")}
          data-testid="fleet-turn-mode" value={turnMode} disabled={composite || expiredBudget || restrictedActive}
          onChange={(e) => { setTurnMode(e.target.value); setRenewConfirmed(false); }}>
          <option value="strict">{t("orchestration.strictCap")}</option>
          <option value="reserve">{t("orchestration.reserveCap")}</option>
        </select>
        <p>{t(turnMode === "reserve" ? "orchestration.reserveCap" : "orchestration.unbounded")}</p>
        <div className="flex flex-wrap gap-2">
          <Button data-testid="fleet-budget-set" disabled={composite || !!observedBudget?.restrictedFunding || !limitNano || expiredBudget || (budgetReset !== "" && !validNextReset) || Boolean(turn && (!turnNano || BigInt(turnNano) > BigInt(limitNano))) || (budgetTarget === "run" && !turn && turnMode === "reserve")}
            onClick={() => {
              invalidateBudget();
              void submit<{ scopeKey: string; limitNano: string }>("budget.set", { scopeKey, limitNano, ...(budgetTarget === "run" && turnNano ? { turnNano, turnMode } : {}),
                ...(canEditPeriod && !fixedBoundary && validNextReset ? { resetAtMs: nextReset } : {}) }, (r) => {
                if (r.scopeKey !== scopeKey || r.limitNano !== limitNano) throw new Error("Invalid budget limit receipt");
                setBudgetReset("");
                setMessageScope(budgetKey);
                return receipt("$" + usd(r.limitNano));
              }, currentBudget);
            }}>{t("orchestration.saveLimit")}</Button>
          <Button ref={readLimit} data-testid="fleet-budget-read" disabled={!scopeKey} onClick={readBudget}>{t("orchestration.checkLimit")}</Button>
        </div>
        {observedBudget?.restrictedFunding && !expiredBudget && <p role="status" data-testid="fleet-limited-active">
          {t("orchestration.limitedActive", { count: observedBudget.restrictedFunding.accounts,
            end: new Date(observedBudget.restrictedFunding.resetAtMs).toISOString() })}
        </p>}
        {observedBudget?.warned80 === true && (
          <p role="status" className="text-[var(--taomni-warning-text)]" data-testid="fleet-budget-warning">
            {t("orchestration.budgetWarningHistory")}
          </p>
        )}
        {canEditPeriod && <div className="space-y-2">
          {!independent && boundary.control}
          {funding && generation && budgetTarget === "run" && expiredBudget && renewalKnown
            && observedBudget.renewalReview && typeof oldReset === "number" && !busy && !boundary.busy
            && !boundary.selected && !boundary.pending && !boundary.localPending && !boundary.decision
            && <FleetIndependentPeriods generation={generation} owner={funding}
              key={JSON.stringify([budgetKey, funding.key, observedBudget.renewalReview, amount, turn, turnMode, budgetReset, renewConfirmed])}
              target={{ runId, scopeKey, renewalReview: observedBudget.renewalReview, resetAtMs: oldReset }}
              budget={observedBudget}
              onRenewed={(reply) => {
                if (!currentBudget() || pending.current || !funding.current()) return;
                invalidateBudget();
                setBudgetReset("");
                setAmount("");
                setTurn("");
                setMessageScope(budgetKey);
                setError(reply ? "" : t("orchestration.limitedUncertain"));
                setMessage(reply ? t("orchestration.limitedApplied", { id: reply.id }) : "");
                if (reply) setBudgetSnapshot({ key: budgetKey, budget: reply.budget });
                readLimit.current?.focus({ preventScroll: true });
              }}
              onOpen={(next) => {
                if (pending.current || !currentBudget() || !funding.current() || next.ownerKey !== funding.key) return;
                setMessage("");
                setError("");
                setBudgetTarget("composite");
                choosePolicy(next.route.scopeKey, next);
              }} />}
          <label className="block">{t("orchestration.budgetPeriodEnd")}
            <input type="datetime-local" className="taomni-input w-full" data-testid="fleet-budget-reset-date"
              disabled={fixedBoundary || boundary.selected || boundary.pending} value={boundary.selected || boundary.pending ? "" : budgetReset} onChange={(e) => { setBudgetReset(e.target.value); setRenewConfirmed(false); }} />
          </label>
          {boundary.localControl}
          {boundary.selected && !boundary.expired && <p>{t("orchestration.periodFixed")}</p>}
          {fixedBoundary && <p>{t("orchestration.budgetBoundaryFixed")}</p>}
          {!observedBudget && <p>{t("orchestration.budgetStatusRequired")}</p>}
          {renewalKnown && <>
            <p data-testid="fleet-budget-history">{t("orchestration.budgetHistoricalSettled", { amount: usd(observedBudget.historicalSettledNano!) })}</p>
            <p data-testid="fleet-budget-late-carry">{t("orchestration.budgetLateCarry", { amount: usd(observedBudget.lateSettledCarryNano!) })}</p>
            <FleetBudgetHistory key={observedBudget.renewalReview} budget={observedBudget} load={(params, accept) => {
              setRenewConfirmed(false);
              return submit<EarlierHistory>("budget.status", params, (value) => {
                accept(value);
                return "";
              }, currentBudget);
            }} />
          </>}
          {expiredBudget && <>
            <p>{t("orchestration.budgetRenewalOnly")}</p>
            {carry && <p data-testid="fleet-budget-hold-review" role="status">{t("orchestration.budgetCarryHint", {
              reserved: usd(observedBudget.reservedNano), unknown: usd(observedBudget.unknownNano),
            })}</p>}
            <p data-testid="fleet-budget-renew-status" role="status">{t(renewalBlocked ?? (renewConfirmed ? "orchestration.budgetRenewalReady" : "orchestration.budgetConsentRequired"))}</p>
            <label className="flex min-h-6 items-start gap-2">
              <input className="taomni-checkbox" type="checkbox" data-testid="fleet-budget-renew-confirm"
                disabled={!!renewalBlocked} checked={renewConfirmed} onChange={(e) => setRenewConfirmed(e.target.checked)} />
              {t(carry ? "orchestration.budgetCarryConsent" : "orchestration.budgetPeriodConsent")}
            </label>
            <Button data-testid="fleet-budget-renew" disabled={!!renewalBlocked || !renewConfirmed} onClick={renewBudget}>{t(carry ? "orchestration.budgetCarryOpen" : "orchestration.budgetRenew")}</Button>
          </>}
        </div>}
        {windowLabel === "main" && run.state === "active" && task.dispatchState === "active" && task.activeDispatchId && (
          <Button data-testid="fleet-branch-read"
            onClick={() => void submit<BranchRef>("domain.execute", {
              action: "git.branch", runId, taskId: task.id, dispatchId: task.activeDispatchId,
            }, (r) => {
              if (r.runId !== runId || r.taskId !== task.id || r.dispatchId !== task.activeDispatchId ||
                  !r.branch || !/^[0-9a-f]{40}$/.test(r.headOid) || !/^[0-9a-f]{40}$/.test(r.baseCommit)) {
                throw new Error("Invalid branch receipt");
              }
              setMessageScope(branchKey);
              return t("orchestration.branchRefState", { branch: r.branch, head: r.headOid, base: r.baseCommit });
            })}>{t("orchestration.inspectBranch")}</Button>
        )}
        {windowLabel === "main" && run.state === "active" && task.dispatchState === "active" && task.activeDispatchId && task.requestedScope?.includes("viewer.read_docx") &&
          <FleetDocxRead key={branchKey} run={run} task={task} />}
        {windowLabel === "main" && run.state === "active" && task.dispatchState === "active" && task.activeDispatchId &&
          task.requestedScope?.includes("fs.stat") && task.requestedScope?.includes("worktree:read") &&
          <FleetFileStat key={"file-stat:" + branchKey} run={run} task={task} />}
        {task.activeDispatchId && <FleetBranchList runId={run.id} taskId={task.id} dispatchId={task.activeDispatchId}
          project={run.projectId} base={run.baseRef} revision={task.revision} />}
        {task.activeDispatchId && <FleetDirectory runId={run.id} taskId={task.id} dispatchId={task.activeDispatchId} />}
        {windowLabel === "main" && task.activeDispatchId && task.dispatchState === "active" && <div>
          <label>{t("orchestration.sessionId")}
            <input className={field} data-testid="fleet-grant-session" value={session} onChange={(e) => setSession(e.target.value)} />
          </label>
          {!canGrant && !grantPending && <p>{t("orchestration.grantScopeRequired")}</p>}
          {grantStatusUnknown && <p role="status" data-testid="fleet-grant-status">{t("orchestration.grantStatusUnknown")}</p>}
          <Button disabled={!session.trim() || grantState === undefined || grantState === "checking" || (grantState === "empty" && !canGrant)} data-testid="fleet-grant-version"
            onClick={() => {
              if (grantStatusUnknown) {
                setGrant({ key: grantKey, state: "checking" });
                setGrantRefresh((revision) => revision + 1);
                return;
              }
              grantLookup.current += 1;
              setGrant({ key: grantKey, state: "checking" });
              const verify = () => { if (mounted.current) setGrantRefresh((revision) => revision + 1); };
              if (grantPending) {
                void submit<{ revoked: boolean }>("domain.execute", { ...grantTarget, action: "session.grant.revoke" },
                  () => t("orchestration.grantRevoked")).finally(verify);
              } else {
                void submit<{ version: string }>("domain.execute", { ...grantTarget, action: "redis.info_readonly",
                  engine: "redis" }, (r) => receipt(r.version)).finally(verify);
              }
            }}>
            {t(grantStatusUnknown ? "orchestration.refresh" : grantPending ? "orchestration.revokeVersion" : "orchestration.grantVersion")}
          </Button>
        </div>}
        {windowLabel === "main" && connected && !locked && capabilities.includes("run.tools") && <FleetMobileOffer
          key={JSON.stringify([generation, epoch, runId, repoRoot, task.id, run.state])}
          generation={generation} subscriptionId={subscriptionId} epoch={epoch} run={run} busy={busy} submit={submit}
          clearProblem={() => setError((value) => value === t("orchestration.phoneChanged") ? "" : value)} />}
        {checkpointScope && <FleetCheckpoint key={checkpointScope} current={checkpoint.current}
          repoRoot={repoRoot} taskId={task.id} busy={busy} submit={submit} />}
        {ready && task.requestedScope?.includes("worktree:write") && run.state === "active" && <>
          <label className="block">{t("orchestration.models")}
            <textarea className={field} data-testid="fleet-race-models" rows={3} value={models} onChange={(e) => setModels(e.target.value)} />
          </label>
          <Button data-testid="fleet-race-create" disabled={!limitNano || !validModels}
            onClick={() => void submit<{ raceId: string }>("race.create",
              { runId, repoRoot, baseRef: task.baseCommit ?? baseRef, objective, models: modelIds, perModelBudgetNano: limitNano },
              (r) => receipt(r.raceId))}>{t("orchestration.raceStart")}</Button>
        </>}
        {group.filter((row) => row.openRaceId).map((row) => <Button key={row.id} disabled={row.state !== "completed"}
          onClick={() => void submit<{ winnerTaskId: string }>("race.select", { raceId: row.openRaceId, winnerTaskId: row.id },
            (r) => receipt(r.winnerTaskId))}>{t("orchestration.selectWinner", { name: row.title })}</Button>)}
        <div>
          <Button data-testid="fleet-pr-preview" onClick={() => {
            setPreview(undefined);
            void submit<Preview>("pr.preview", { repoRoot, baseRef, title: objective.split("\n")[0] },
              (r) => { setPreview(r); return r.steps.map((s) => s.step).join(" → "); });
          }}>{t("orchestration.prPreview")}</Button>
          {preview && <p>{preview.branch} · {preview.headOid} · {preview.changedFiles.join(", ")}</p>}
        </div>
        {!task.parentTaskId && <div className="space-y-2">
          <label className="block">{t("orchestration.prRepo")}
            <input {...pr.repository} data-testid="fleet-pr-repository" value={repoId} onChange={(e) => { setRepoId(e.target.value); setDelivery(undefined); }} />
          </label>
          {pr.repoHint}
          <details data-testid="fleet-delivery">
            <summary>{t("orchestration.delivery")}</summary>
            <p>{t("orchestration.deliveryNote")}</p>
            {!delivery && <label className="block">{t("orchestration.deliveryTitle")}
              <input className={field} data-testid="fleet-delivery-title" value={deliveryTitle}
                onChange={(e) => setDeliveryTitle(e.target.value)} />
            </label>}
            {!delivery && <div className="flex flex-wrap gap-2">
              <Button onClick={() => void apply("reconcile")}>{t("orchestration.reconcile")}</Button>
              <Button data-testid="fleet-review-commit" disabled={invalidTitle} onClick={() => void review("commit")}>{t("orchestration.stepCommit")}</Button>
              <Button data-testid="fleet-review-push" disabled={!repoId} onClick={() => void review("push")}>{t("orchestration.stepPush")}</Button>
              <Button data-testid="fleet-review-pr" disabled={!repoId || invalidTitle} onClick={() => void review("create_pr")}>{t("orchestration.stepCreate")}</Button>
            </div>}
            {delivery && <div data-testid="fleet-delivery-preview">
              <strong>{delivery.preview.step} · {delivery.preview.title}</strong>
              <p>{delivery.preview.root} · {delivery.preview.repoId} · {delivery.preview.branch} → {delivery.preview.base}</p>
              <p>HEAD · {delivery.preview.head} · Tree · {delivery.preview.tree} · {delivery.preview.base} · {delivery.preview.baseOid}</p>
              <ul>{delivery.preview.files.map((name) => <li key={name}>{name}</li>)}</ul>
              <Button data-testid="fleet-delivery-approve" onClick={() => void apply("approve")}>{t("orchestration.confirmStep")}</Button>
              <Button onClick={() => void apply("reconcile")}>{t("orchestration.reconcile")}</Button>
              <Button data-testid="fleet-delivery-discard" onClick={() => setDelivery(undefined)}>{t("orchestration.discardPreview")}</Button>
            </div>}
          </details>
          <label className="block">{t("orchestration.prNumber")}
            <input {...pr.number} data-testid="fleet-pr-number" inputMode="numeric" value={number} onChange={(e) => setNumber(e.target.value)} />
          </label>
          {pr.numberHint}
          <fieldset className="flex flex-wrap gap-2" disabled={!repoId || !number || pr.repository["aria-invalid"] || pr.number["aria-invalid"]}>
            <Button disabled={!preview} onClick={() => void watch("start")}>{t("orchestration.watchStart")}</Button>
            <Button onClick={() => void watch("pause")}>{t("orchestration.watchPause")}</Button>
            <Button onClick={() => void watch("resume")}>{t("orchestration.watchResume")}</Button>
          </fieldset>
          {!busy && connected && !locked && windowLabel === "main" && capabilities.includes("pr.checks")
            && (run.state === "active" || run.state === "settled") && <FleetPrChecks
              key={JSON.stringify([generation, epoch, runId, run.state, task.id, task.revision, repoId, number])}
              generation={generation} epoch={epoch} runId={runId} taskId={task.id} revision={task.revision}
              repoId={repoId} number={number} readButton={pr.readButton} />}
        </div>}
        {ready && task.requestedScope?.includes("worktree:write") && <div className="space-y-2">
          <p>{t("orchestration.cronBudgetBinding", { scope: triggerScope })}</p>
          <label className="block">{t("orchestration.cronSchedule")}
            <input className={field} data-testid="fleet-cron-schedule" value={schedule} placeholder="0 9 * * *" onChange={(e) => setSchedule(e.target.value)} />
          </label>
          <Button data-testid="fleet-cron-start" disabled={!schedule.trim() || !cronBudgetValid} onClick={() => void submit<{ triggerId: string; budgetReady: boolean }>("trigger.register",
            { id: trigger, kind: "cron", projectId: repoRoot, timezone: "UTC", schedule,
              templateObjective: objective, leadAgent: run.leadAgent, baseRef, budgetScopeKey: triggerScope,
              estimatedTurnNano: turnNano, turnMode, strictBudget: true },
            (r) => receipt(r.triggerId) + (r.budgetReady ? "" : " · " + t("orchestration.cronBudgetBlocked")))}>
            {t("orchestration.cronStart")}</Button>
          <Button onClick={() => void submit<{ triggerId: string }>("trigger.register", { id: trigger, enabled: false },
            (r) => receipt(r.triggerId))}>{t("orchestration.cronPause")}</Button>
        </div>}
      </fieldset>
      {windowLabel === "main" && connected && !locked && <FleetHistorySearch
        key={JSON.stringify([generation, runId, task.id, epoch])} runId={runId} taskId={task.id} generation={generation} epoch={epoch} />}
      {message && (!messageScope || messageScope === branchKey || messageScope === budgetKey || messageScope === checkpointScope) && <p role="status" data-testid="fleet-tools-result">{message}</p>}
      {error && !withdrawn && <p role="alert" data-testid="fleet-tools-error">{error}</p>}
    </div>
  </Modal>;
}
