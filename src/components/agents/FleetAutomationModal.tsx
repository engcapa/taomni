import { useSubscriptionBoundary } from "./FleetSubscriptionBoundary";
import { FleetManualBudgetEnd, useManualBudgetEnd, validBudgetEnd } from "./FleetManualBudgetEnd";
import { FleetBudgetHistory } from "./FleetBudgetHistory";
import { FleetWebhookReceipts } from "./FleetWebhookReceipts";
import { supportsWebhookReview, webhookTarget, type ReviewList } from "../../lib/orchestration/webhookReceipts";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { budgetRejection, budgetRequest } from "../../lib/orchestration/budgetRequest";
import { orchestrationRequest, type AutomationTrigger } from "../../lib/orchestration/ipc";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";
import { nanoUsd } from "./FleetRunTools";
import { completeBudgetPeriod, matchingRenewal, readableBudget, usd, type Budget } from "./budgetPeriod";

function IndependentBudget({ trigger, generation }: { trigger: AutomationTrigger; generation: string }) {
  const t = useT();
  const scopeKey = trigger.budgetScopeKey;
  const editable = scopeKey === `trigger:${trigger.id}`;
  const [budget, setBudget] = useState<Budget>();
  const [limit, setLimit] = useState("");
  const [consent, setConsent] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [message, setMessage] = useState("");
  const active = useRef(false);
  const epoch = useVaultStore((s) => s.securityEpoch);
  const origin = trigger.kind === "cron" && trigger.id.startsWith("cron-") ? trigger.id.slice(5) : "";
  const owned = useOrchestrationStore((s) => s.runs.some((r) => r.id === origin && r.projectId === trigger.projectId && r.state === "active"));
  useLayoutEffect(() => { active.current = true; return () => { active.current = false; }; }, []);
  const current = () => {
    const owner = useOrchestrationStore.getState();
    const vault = useVaultStore.getState();
    return active.current && owner.generation === generation && owner.connected && owner.windowLabel === "main"
      && vault.securityEpoch === epoch && !vault.requiresUnlock && !vault.transitionPending && vault.state !== "locked";
  };
  const limitNano = nanoUsd(limit);
  const old = budget?.resetAtMs;
  const manual = useManualBudgetEnd(old, () => setConsent(false));
  const { expired, fixed } = manual;
  const reviewed = !!scopeKey && !!budget && completeBudgetPeriod(budget, scopeKey);
  const boundary = useSubscriptionBoundary({
    limitNano, manualEnd: manual.end,
    runId: owned ? origin : "", generation, epoch, onChange: () => setConsent(false),
    trigger: { id: trigger.id, kind: trigger.kind, projectId: trigger.projectId },
    budget: editable && reviewed && expired && !trigger.credentialRequirementPending && !trigger.credentialReviewRequired
      ? budget : undefined,
  });
  const resetAtMs = boundary.end ?? manual.end;
  const validDate = validBudgetEnd(resetAtMs);
  const carry = reviewed && expired && !!budget.carryReview;
  const canRenew = reviewed && !boundary.busy && !boundary.localPending && !boundary.pending && !boundary.expired && !budget.previousPeriodUnresolved && (carry ||
    (!budget.actorRecoveryRequired && budget.reservedNano === "0" && budget.unknownNano === "0"))
    && validDate && typeof old === "number" && resetAtMs > old && !!limitNano;
  async function request<T>(command: "budget.status" | "budget.set", params: Record<string, unknown>, apply: (value: T) => void) {
    if (busy || !current()) return;
    setBusy(true); setError(""); setMessage(""); setConsent(false);
    try {
      const response = await budgetRequest<T>(command, params).catch(() => {
        throw new Error(t(command === "budget.status" ? "orchestration.readFailure"
          : params.renewExpectedResetAtMs !== undefined ? "orchestration.budgetRenewalUnconfirmed"
          : "orchestration.budgetChangeUnconfirmed"));
      });
      if (!current()) return;
      if (!response.ok || !response.result) {
        throw new Error(t(budgetRejection(response.error?.messageKey)));
      }
      apply(response.result);
    } catch (e) {
      if (current() && params.historyBeforeMs !== undefined) {
        setBudget(undefined);
        setError(t("orchestration.historyChanged"));
      } else if (current()) setError(e instanceof Error ? e.message : t("orchestration.readFailure"));
    }
    finally { if (current()) setBusy(false); }
  }
  const read = () => {
    setBudget(undefined);
    if (!scopeKey) return;
    void request<Budget>("budget.status", { scopeKey }, (value) => {
      if (!readableBudget(value, scopeKey)) throw new Error(t("orchestration.readFailure"));
      if (typeof value.resetAtMs === "number" && value.resetAtMs > Date.now()) manual.clear();
      setBudget(value);
    });
  };
  const save = (renew: boolean) => {
    if (!scopeKey || !editable || !limitNano || (renew && (!canRenew || !consent))) return;
    if (!manual.current(renew ? boundary.end : undefined)) return;
    if (renew && boundary.decision && !boundary.submitted()) return;
    setBudget(undefined);
    const params = { scopeKey, limitNano, ...(renew ? { renewExpectedResetAtMs: old, resetAtMs, renewalReview: budget?.renewalReview,
      ...(boundary.decision ? { subscriptionBoundary: boundary.decision } : {}),
      ...(carry ? { carryReview: budget.carryReview } : {}) } : !fixed && validDate ? { resetAtMs } : {}) };
    void request<Budget>("budget.set", params, (value) => {
      if (renew) {
        if (!budget || !matchingRenewal(value, scopeKey, budget, resetAtMs, limitNano)
          || !boundary.acknowledged(value)) {
          throw new Error(t("orchestration.budgetRenewalUnconfirmed"));
        }
        setBudget(value); manual.clear(); setMessage(t(carry ? "orchestration.budgetCarried" : "orchestration.budgetRenewed"));
      } else {
        if (value.scopeKey !== scopeKey || value.limitNano !== limitNano) throw new Error(t("orchestration.budgetChangeUnconfirmed"));
        manual.clear();
        setMessage(t("orchestration.receipt", { id: scopeKey }));
      }
    }).finally(boundary.finished);
  };
  return <section className="space-y-2 border-t border-[var(--taomni-card-border)] pt-3" data-testid="fleet-automation-budget">
    <p>{t("orchestration.budgetTarget")} · {scopeKey ?? t("orchestration.automationInvalidBudget")}</p>
    <Button data-testid="fleet-automation-budget-read" disabled={busy || !scopeKey} onClick={read}>{t("orchestration.checkLimit")}</Button>
    {budget && <>
      <p>{t("orchestration.balance", { limit: usd(budget.limitNano), spent: usd(budget.settledNano), reserved: usd(budget.reservedNano), unknown: usd(budget.unknownNano) })}</p>
      {budget.warned80 === true && <p role="status" className="text-[var(--taomni-warning-text)]">{t("orchestration.budgetWarningHistory")}</p>}
      {typeof old === "number" && <p>{t("orchestration.budgetResetAt", { time: new Date(old).toLocaleString() })}</p>}
      {scopeKey && completeBudgetPeriod(budget, scopeKey) && <>
        <p>{t("orchestration.budgetHistoricalSettled", { amount: usd(budget.historicalSettledNano!) })}</p>
        <p>{t("orchestration.budgetLateCarry", { amount: usd(budget.lateSettledCarryNano!) })}</p>
        <FleetBudgetHistory key={budget.renewalReview} budget={budget}
          load={(params, accept) => request("budget.status", params, accept)} />
      </>}
    </>}
    {editable ? <fieldset className="space-y-2" disabled={busy}>
      <label className="block">{t("orchestration.limitUsd")}<input data-testid="fleet-automation-limit" className="taomni-input w-full" inputMode="decimal" value={limit} onChange={(e) => { setLimit(e.target.value); setConsent(false); }} /></label>
      {boundary.control}
      {boundary.selected && !boundary.expired && <p>{t("orchestration.periodFixed")}</p>}
      <FleetManualBudgetEnd data-testid="fleet-automation-reset-date" manual={manual}
        suppressed={boundary.selected || boundary.pending} />
      {boundary.localControl}
      {fixed && <p>{t("orchestration.budgetBoundaryFixed")}</p>}
      {expired ? <>
        {carry && <p role="status">{t("orchestration.budgetCarryHint", {
          reserved: usd(budget.reservedNano), unknown: usd(budget.unknownNano),
        })}</p>}
        <p>{t(canRenew ? "orchestration.budgetConsentRequired"
          : boundary.busy ? "orchestration.periodChecking" : boundary.expired ? "orchestration.periodFailed"
          : boundary.localPending ? "orchestration.localPeriodPending"
          : boundary.pending ? "orchestration.periodSourcesPending"
          : !reviewed ? "orchestration.budgetStatusRequired"
          : !carry && budget.actorRecoveryRequired ? "orchestration.budgetActorRecoveryRequired"
          : !carry && (budget.previousPeriodUnresolved || budget.unknownNano !== "0" || budget.reservedNano !== "0")
            ? "orchestration.budgetPreviousPeriodUnresolved"
            : !validDate ? "orchestration.budgetRenewalDateRequired" : "orchestration.budgetRenewalLimitRequired")}</p>
        <label className="flex min-h-6 items-start gap-2"><input type="checkbox" data-testid="fleet-automation-renew-confirm" className="taomni-checkbox" checked={consent && validDate} disabled={!canRenew} onChange={(e) => setConsent(e.target.checked)} />{t(carry ? "orchestration.budgetCarryConsent" : "orchestration.budgetPeriodConsent")}</label>
        <Button data-testid="fleet-automation-renew" disabled={!canRenew || !consent} onClick={() => save(true)}>{t(carry ? "orchestration.budgetCarryOpen" : "orchestration.budgetRenew")}</Button>
      </> : <Button data-testid="fleet-automation-budget-save" disabled={!limitNano || (manual.entered && !validDate)} onClick={() => save(false)}>{t("orchestration.saveLimit")}</Button>}
    </fieldset> : <p>{t("orchestration.automationRunBudget")}</p>}
    {message && <p role="status">{message}</p>}{error && <p role="alert">{error}</p>}
  </section>;
}

export function FleetAutomationModal({ onClose }: { onClose: () => void }) {
  const t = useT();
  const { generation, connected, windowLabel } = useOrchestrationStore();
  const [rows, setRows] = useState<AutomationTrigger[]>([]);
  const [reviewGeneration, setReviewGeneration] = useState<string>();
  const [selectedId, setSelectedId] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const serial = useRef(0);
  const epoch = useVaultStore((s) => s.securityEpoch);
  const locked = useVaultStore((s) => s.requiresUnlock || s.transitionPending || s.state === "locked");
  const eligible = connected && windowLabel === "main";
  const current = (request: number) => request === serial.current && useOrchestrationStore.getState().generation === generation && useOrchestrationStore.getState().connected;
  const refresh = async () => {
    const request = ++serial.current;
    setBusy(true); setError(""); setRows([]); setReviewGeneration(undefined);
    const id = "trigger-list-" + crypto.randomUUID();
    const response = await orchestrationRequest<ReviewList>("trigger.list",
      !locked && generation ? { webhookReview: true, generation } : {}, id);
    if (!current(request)) return;
    const items = response.result?.triggers;
    if (!response.ok || !Array.isArray(items) || items.some((row) => !row.id || typeof row.enabled !== "boolean" || !row.projectId)) {
      setError(response.error?.messageKey ?? t("orchestration.readFailure")); setBusy(false); return;
    }
    if (supportsWebhookReview(response, id, generation)) setReviewGeneration(generation);
    setRows(items); setSelectedId((id) => items.some((row) => row.id === id) ? id : items[0]?.id ?? ""); setBusy(false);
  };
  useEffect(() => {
    if (eligible) void refresh();
    else { setRows([]); setSelectedId(""); }
    return () => { serial.current++; };
  }, [eligible, generation]);
  const selected = rows.find((row) => row.id === selectedId);
  const webhook = selected && reviewGeneration === generation && rows.filter((row) => row.id === selectedId).length === 1
    ? webhookTarget(selected, generation) : undefined;
  const toggle = async () => {
    if (!eligible || !selected || busy) return;
    const request = ++serial.current;
    const enabled = !selected.enabled;
    setBusy(true); setError("");
    const res = await orchestrationRequest<{ triggerId: string; enabled: boolean }>("trigger.register", { id: selected.id, enabled });
    if (!current(request)) return;
    if (!res.ok || res.result?.triggerId !== selected.id || res.result.enabled !== enabled) {
      setRows([]); setError(res.error?.messageKey ?? t("orchestration.readFailure")); setBusy(false); return;
    }
    void refresh();
  };
  const confirmLegacy = async () => {
    if (!eligible || !selected?.credentialReviewRequired || busy) return;
    const request = ++serial.current;
    setBusy(true); setError("");
    const res = await orchestrationRequest<{triggerId: string; enabled: boolean; credentialReady: boolean}>("trigger.register", { id: selected.id, confirmNoCredentialRequired: true });
    if (!current(request)) return;
    if (!res.ok || res.result?.triggerId !== selected.id || res.result.enabled !== false || res.result.credentialReady !== true) {
      setRows([]); setError(res.error?.messageKey ?? t("orchestration.readFailure")); setBusy(false); return;
    }
    void refresh();
  };
  return <Modal title={t("orchestration.automationTitle")} testId="fleet-automation-modal" initialFocus='[data-testid="fleet-automation-close"]' onCancel={onClose} closeLabel={t("orchestration.settingsClose")}
    footer={<Button data-testid="fleet-automation-close" onClick={onClose}>{t("orchestration.settingsClose")}</Button>}>
    <div className="space-y-3 text-xs break-words text-[var(--taomni-text)]">
      <Button disabled={!eligible || busy} onClick={() => void refresh()}>{t("orchestration.refresh")}</Button>
      {!busy && !error && rows.length === 0 && <p>{t("orchestration.automationEmpty")}</p>}
      {!!rows.length && <label className="block">{t("orchestration.automationSelect")}<select className="taomni-input w-full" data-testid="fleet-automation-select" value={selectedId} disabled={busy} onChange={(e) => setSelectedId(e.target.value)}>
        {rows.map((row) => <option key={row.id} value={row.id}>{row.objective || row.id} · {row.id}</option>)}
      </select></label>}
      {selected && <>
        <p>{selected.projectId} · {selected.kind} · {selected.schedule} · {selected.timezone}</p>
        <p>{t(selected.enabled ? "orchestration.automationEnabled" : "orchestration.automationPaused")}</p>
        {selected.blockedReason && <p>{selected.blockedReason}</p>}
        {selected.credentialReviewRequired && <><p>{t("orchestration.automationLegacyCredential")}</p>
          <Button data-testid="fleet-automation-confirm-no-credential" disabled={busy || !eligible} onClick={() => void confirmLegacy()}>{t("orchestration.automationConfirmNoCredential")}</Button></>}
        {!selected.credentialReviewRequired && selected.credentialRequirementPending && <p>{t("orchestration.automationCredentialPending")}</p>}
        <Button data-testid="fleet-automation-toggle" disabled={busy || !eligible || (!selected.enabled && selected.credentialRequirementPending)} onClick={() => void toggle()}>{t(selected.enabled ? "orchestration.cronPause" : "orchestration.automationResume")}</Button>
        {webhook && eligible && !busy && !locked && <FleetWebhookReceipts key={JSON.stringify([webhook, epoch])} target={webhook} />}
        {eligible && !busy && !locked && <IndependentBudget key={JSON.stringify([generation, epoch, selected])} generation={generation} trigger={selected} />}
      </>}
      {error && <p role="alert">{error}</p>}
    </div>
  </Modal>;
}
