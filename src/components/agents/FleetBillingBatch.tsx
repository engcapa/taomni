import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useLocale, useT } from "../../lib/i18n";
import {
  applyBillingBatch, dismissBillingBatch, parseBillingBatch, reviewBillingBatch,
  type BatchSummary, type Review,
} from "../../lib/orchestration/billingBatch";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { usd } from "./budgetPeriod";

type Props = { generation: string; owned: () => boolean; onClose: () => void };
type Progress = "review" | "apply" | "dismiss";
type Notice = "batchReviewFailed" | "batchCancelled" | "batchDiscardFailed" | "batchExpired" | "batchUncertain";

export function BatchDetails({ summary, applied }: { summary: BatchSummary; applied: boolean }) {
  const t = useT();
  const { totals, currency, items } = summary;
  const money = (value: string) => "USD " + usd(value);
  const breakdown = (row: BatchSummary["items"][number]) => [
    t("orchestration.billGross") + " " + currency + " " + usd(row.grossNano),
    t("orchestration.billDiscount") + " " + currency + " " + usd(row.discountNano),
    ...(row.coveredNano !== null ? [t("orchestration.billCovered") + " " + currency + " " + usd(row.coveredNano)] : []),
  ].join(" · ");
  return <section className="space-y-2 break-all tabular-nums" data-testid="usage-batch-summary">
    <h3 role="status" className="font-medium">{t(applied ? "orchestration.batchSaved" : "orchestration.batchReady",
      { count: items.length })}</h3>
    <p>{summary.provider} · {summary.accountAlias}{summary.planId && " · " + summary.planId}</p>
    <p>{t("orchestration.billCycle")} {new Date(summary.cycleStartMs).toISOString()} – {new Date(summary.cycleEndMs).toISOString()}</p>
    <div className="flex flex-wrap gap-2">
      <span>{t("orchestration.billNet")} {currency} {usd(totals.totalNano)}</span>
      <strong>{t("orchestration.billBudget")} {money(totals.budgetNano)}</strong>
      <span>{t("orchestration.batchNewSum")} {money(totals.newNano)}</span>
      <span>{t("orchestration.batchAdded")} {money(totals.addedNano)}</span>
      <span>{t("orchestration.batchReduced")} {money(totals.reducedNano)}</span>
      <span>{t("orchestration.batchHeld", { count: totals.held })}</span>
    </div>
    <p className="text-[var(--taomni-text-muted)]">{t("orchestration.batchExplanation")}</p>
    {totals.breaches > 0 && <p role="alert" className="text-[var(--taomni-danger)]">
      {t("orchestration.batchBreaches", { count: totals.breaches })} · {t("orchestration.billBreach")}
    </p>}
    <ol className="space-y-1">
      {items.map((row) => <li className="border-t border-[var(--taomni-card-border)] pt-1" key={row.receiptId}>
        <p>{row.receiptId} · {row.dispatchId} · {t(row.held ? "orchestration.billHeld" : "orchestration.billSettled")}</p>
        <p>{row.prior
          ? t("orchestration.batchPrior") + " v" + row.prior.revision + " · " + currency + " " + usd(row.prior.totalNano) + " · " + money(row.prior.budgetNano)
          : t("orchestration.batchNew")}</p>
        {row.prior?.coveredNano != null && <p>{t("orchestration.batchPrior")} · {t("orchestration.billCovered")} {currency} {usd(row.prior.coveredNano)}</p>}
        <p>{breakdown(row)}</p>
        <p>v{row.revision} · {currency} {usd(row.totalNano)} · {money(row.budgetNano)}
          {row.replay && " · " + t("orchestration.batchReplay")}</p>
        {row.ceiling && <p>{t("orchestration.billCeiling", { amount: usd(row.ceiling.totalNanoUsd) })}
          {row.ceiling.breached && " · " + t("orchestration.billBreach")}</p>}
      </li>)}
    </ol>
  </section>;
}

export function FleetBillingBatch({ generation, owned, onClose }: Props) {
  const t = useT();
  const { locale } = useLocale();
  const [raw, setRaw] = useState("");
  const [review, setReview] = useState<Review>();
  const [saved, setSaved] = useState<BatchSummary>();
  const [agreed, setAgreed] = useState(false);
  const [busy, setBusy] = useState<Progress>();
  const [notice, setNotice] = useState<Notice>();
  const epoch = useVaultStore((s) => s.securityEpoch);
  const active = useRef(false);
  const operation = useRef<Progress | null>(null);
  const outstanding = useRef<Review | null>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const close = useRef<HTMLButtonElement>(null);
  const focus = useRef<"cancel" | "input" | "close">("input");
  const input = useMemo(() => parseBillingBatch(generation, raw), [generation, raw]);
  const hint = useId();
  const invalid = !!raw && !input;

  function live() {
    const vault = useVaultStore.getState();
    const owner = useOrchestrationStore.getState();
    return owned() && active.current && vault.securityEpoch === epoch && !vault.transitionPending
      && !vault.requiresUnlock && vault.state !== "locked" && owner.connected
      && owner.windowLabel === "main" && owner.generation === generation && owner.capabilities.includes("usage-ledger");
  }

  useLayoutEffect(() => {
    active.current = true;
    field.current?.focus();
    return () => {
      active.current = false;
      if (outstanding.current && !operation.current) void dismissBillingBatch(outstanding.current).catch(() => {});
      outstanding.current = null;
    };
  }, []);
  useLayoutEffect(() => {
    if (busy) return;
    const doc = (cancel.current ?? close.current)?.ownerDocument;
    if (!doc || (doc.activeElement && doc.activeElement !== doc.body && doc.activeElement !== cancel.current)) return;
    const destination = focus.current === "input" ? field : focus.current === "cancel" ? cancel : close;
    destination.current?.focus();
  }, [busy, review]);
  useEffect(() => {
    if (!review) return;
    const timer = setTimeout(() => {
      if (!live() || operation.current) return;
      focus.current = "input";
      setReview(undefined);
      setAgreed(false);
      outstanding.current = null;
      setNotice("batchExpired");
    }, Math.max(0, review.expiresAtMs - Date.now()));
    return () => clearTimeout(timer);
  }, [review, epoch, generation]);

  function edit(value: string) {
    setRaw(value);
    setNotice(undefined);
    setSaved(undefined);
    setAgreed(false);
  }

  async function perform(action: Progress) {
    if (operation.current || !live() || !input || (action === "review") === !!review || (action === "apply" && !agreed)) return;
    operation.current = action;
    if (action === "apply" || action === "dismiss") outstanding.current = null;
    setBusy(action);
    setNotice(undefined);
    setAgreed(false);
    focus.current = "input";
    try {
      if (action === "review") {
        const proposal = await reviewBillingBatch(input);
        if (!live()) {
          void dismissBillingBatch(proposal).catch(() => {});
          return;
        }
        outstanding.current = proposal;
        focus.current = "cancel";
        setReview(proposal);
      } else if (review && action === "dismiss") {
        await dismissBillingBatch(review);
        if (live()) setNotice("batchCancelled");
      } else if (review) {
        const receipt = await applyBillingBatch(input, review);
        if (!live()) return;
        focus.current = "close";
        setRaw("");
        setSaved(receipt);
      }
    } catch {
      if (live()) setNotice(action === "review" ? "batchReviewFailed" : action === "apply" ? "batchUncertain" : "batchDiscardFailed");
    } finally {
      operation.current = null;
      if (live()) {
        if (action !== "review") {
          setReview(undefined);
        }
        setBusy(undefined);
      }
    }
  }

  return <div className="space-y-2 text-xs">
    {!review && <div className="space-y-1">
      <label className="block">{t("orchestration.batchInput")}
        <textarea ref={field} data-testid="usage-batch-input" className="taomni-input taomni-mono w-full"
          rows={4} autoComplete="off" spellCheck={false} value={raw} disabled={!!busy} aria-invalid={invalid} aria-describedby={hint}
          onChange={(event) => edit(event.target.value)}
          onKeyDown={(event) => {
            if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
            if (event.key === "Escape" && raw) {
              event.preventDefault();
              event.stopPropagation();
              edit("");
            } else if (event.key === "Enter" && (event.ctrlKey || event.metaKey) && !event.repeat) {
              event.preventDefault();
              void perform("review");
            }
          }} />
      </label>
      <p id={hint} data-testid="usage-batch-hint"
        className={invalid ? "text-[var(--taomni-danger)]" : "text-[var(--taomni-text-muted)]"}>
        {t(invalid ? "orchestration.batchInvalid" : "orchestration.batchHint")}
      </p>
    </div>}
    {notice && <p data-testid="usage-batch-status" role={notice === "batchCancelled" ? "status" : "alert"}>
      {t(`orchestration.${notice}`)}
    </p>}
    {saved && <BatchDetails summary={saved} applied />}
    {review && <>
      <BatchDetails summary={review.summary} applied={false} />
      <p>{t("orchestration.batchExpires", { time: new Date(review.expiresAtMs).toLocaleTimeString(locale) })}</p>
      <label className="flex min-h-6 items-center gap-2">
        <input className="taomni-checkbox" type="checkbox" data-testid="usage-batch-consent"
          checked={agreed} disabled={!!busy} onChange={(e) => setAgreed(e.target.checked)} />
        {t("orchestration.batchConsent")}
      </label>
    </>}
    <div key={review ? "decision" : "entry"} className="flex flex-wrap gap-2">
      {review ? <>
        <Button ref={cancel} data-testid="usage-batch-cancel" busy={busy === "dismiss"} disabled={!!busy}
          onClick={() => void perform("dismiss")}>{t("orchestration.batchCancel")}</Button>
        <Button data-testid="usage-batch-apply" busy={busy === "apply"} disabled={!!busy || !agreed}
          onClick={() => void perform("apply")}>{t("orchestration.batchApply")}</Button>
      </> : <>
        <Button ref={close} data-testid="usage-batch-close" disabled={!!busy} onClick={onClose}>{t("orchestration.batchClose")}</Button>
        <Button data-testid="usage-batch-review" busy={busy === "review"} disabled={!!busy || !input}
          onClick={() => void perform("review")}>{t("orchestration.batchReview")}</Button>
      </>}
    </div>
  </div>;
}
