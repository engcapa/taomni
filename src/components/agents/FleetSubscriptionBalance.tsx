import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import {
  applyBalance, balanceHistory, compareBalance, dismissBalance, parseSubscription, reviewBalance,
  type Balance, type Detail, type Page, type Review, type Summary,
} from "../../lib/orchestration/subscriptionBalance";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useUsageOwner } from "./useUsageOwner";
import { Button } from "../ui/Button";
import { useSubscriptionComparison } from "./FleetSubscriptionComparison";
import { FleetSubscriptionInbox } from "./FleetSubscriptionInbox";
import { usd } from "./budgetPeriod";

type Action = "history" | "next" | "compare" | "review" | "apply" | "dismiss";
type Notice = "balanceVerified" | "balanceRejected" | "balanceExpired" | "balanceDismissed" | "balanceSaved"
  | "balanceUnconfirmed" | "balanceUnavailable" | "balanceDiscarded";

const utc = (ms: number) => new Date(ms).toISOString();
const money = (entry: Balance, n: string) => entry.currency + " " + usd(n);

function Amounts({ value }: { value: Balance }) {
  const t = useT();
  return <div className="space-y-1 break-all tabular-nums">
    <p>{value.provider} · {value.accountAlias} · {value.planId} · v{value.revision}</p>
    <p>{t("orchestration.billCycle")} {utc(value.cycleStartMs)} – {utc(value.cycleEndMs)}</p>
    <p>{t("orchestration.balanceObserved")} {utc(value.observedAtMs)} · {t("orchestration.balanceIssued")} {utc(value.issuedAtMs)}</p>
    <div className="flex flex-wrap gap-x-3 gap-y-1">
      <span>{t("orchestration.balanceGranted")} {money(value, value.grantedNano)}</span>
      <span>{t("orchestration.balanceUsed")} {money(value, value.usedNano)}</span>
      <strong>{t("orchestration.balanceRemaining")} {money(value, value.remainingNano)}</strong>
    </div>
  </div>;
}

function Comparison({ entry, detail }: { entry: Balance; detail: Detail }) {
  const t = useT();
  const extended = fleet((s) => s.capabilities.includes("billing.comparisonScan"));
  return <div role="status" className="space-y-1 break-words tabular-nums" data-testid="usage-balance-comparison">
    {detail.status !== "verified" ? t(detail.status === "tooMany"
      ? extended ? "orchestration.comparisonDeferred" : "orchestration.balanceTooMany"
      : "orchestration.balanceMissing") : <>
      <p>{detail.turns === 0 ? t("orchestration.balanceNoBills") : t("orchestration.balanceLocal", {
        count: detail.turns, amount: money(entry, detail.coveredNano), held: detail.held, newer: detail.newer,
      })}</p>
      {detail.aboveReported && <p className="text-[var(--taomni-warning-text)]">{t("orchestration.balanceAbove")}</p>}
    </>}
    <p className="text-[var(--taomni-text-muted)]">{t("orchestration.balanceIndependent")}</p>
  </div>;
}

function SummaryView({ value }: { value: Summary }) {
  const t = useT();
  return <div className="space-y-2" data-testid="usage-balance-summary">
    {value.previous && !value.replay && <div>
      <p className="font-medium">{t("orchestration.balancePrior")}</p>
      <Amounts value={value.previous} />
    </div>}
    <p className="font-medium">{t(value.replay ? "orchestration.balanceReplay" : "orchestration.balanceIncoming")}</p>
    <Amounts value={value.balance} />
    <Comparison entry={value.balance} detail={value.detail} />
  </div>;
}

export function FleetSubscriptionBalance({ generation, epoch }: { generation: string; epoch: number }) {
  const owner = useUsageOwner(generation, epoch, "billing.subscription");
  return owner.key ? <BalancePanel key={owner.key} generation={generation} epoch={epoch} owned={owner.current} /> : null;
}

function BalancePanel({ generation, epoch, owned }: { generation: string; epoch: number; owned: () => boolean }) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const access = useUsageOwner(generation, epoch, "billing.subscriptionInbox");
  const enabled = !!access.key;
  const [inboxKey, setInbox] = useState<string | null>(null);
  const inbox = enabled && inboxKey === access.key;
  const inboxButton = useRef<HTMLButtonElement>(null);
  const returning = useRef(false);
  const [page, setPage] = useState<Page>();
  const [selected, setSelected] = useState(0);
  const [detail, setDetail] = useState<Detail>();
  const [raw, setRaw] = useState("");
  const [review, setReview] = useState<Review>();
  const [saved, setSaved] = useState<Summary>();
  const [confirmed, setConfirmed] = useState(false);
  const [notice, setNotice] = useState<Notice>();
  const [busy, setBusy] = useState<Action>();
  const operation = useRef<Action | null>(null);
  const outstanding = useRef<Review | null>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const dismiss = useRef<HTMLButtonElement>(null);
  const refresh = useRef<HTMLButtonElement>(null);
  const active = useRef(false);
  const hint = useId();
  const input = useMemo(() => parseSubscription(generation, raw), [generation, raw]);
  const entry = page?.items[selected];
  const scan = useSubscriptionComparison(generation, epoch, open && !inbox && !busy ? entry : undefined);
  const comparison = scan.enabled ? scan.detail : detail;
  useLayoutEffect(() => { setDetail(undefined); }, [scan.enabled]);
  const invalid = !!raw && !input;

  function live() {
    return active.current && owned();
  }

  useLayoutEffect(() => {
    active.current = true;
    return () => {
      active.current = false;
      const ticket = outstanding.current;
      outstanding.current = null;
      if (ticket && !operation.current) void dismissBalance(generation, ticket.review).catch(() => {});
    };
  }, [generation]);
  useLayoutEffect(() => {
    if (!open || busy || inbox) return;
    if (returning.current) {
      returning.current = false;
      (inboxButton.current ?? refresh.current)?.focus();
      return;
    }
    const doc = trigger.current?.ownerDocument;
    if (doc && doc.activeElement && doc.activeElement !== doc.body) return;
    (review ? dismiss : saved ? refresh : field).current?.focus();
  }, [open, busy, review, saved, inbox, enabled]);
  useEffect(() => {
    if (!review) return;
    const handle = setTimeout(() => {
      if (!live() || operation.current) return;
      outstanding.current = null;
      setReview(undefined);
      setConfirmed(false);
      setRaw("");
      setNotice("balanceExpired");
    }, Math.max(0, review.expiresAtMs - Date.now()));
    return () => clearTimeout(handle);
  }, [review, epoch, generation]);

  async function run(action: Action) {
    if (!live() || operation.current || (review && action !== "apply" && action !== "dismiss")
      || (action === "apply" && (!confirmed || !input || !review))
      || (action === "review" && !input) || (action === "dismiss" && !review)
      || (action === "next" && !page?.cursor) || (action === "compare" && !entry)) return;
    operation.current = action;
    if (action === "apply" || action === "dismiss") outstanding.current = null;
    setBusy(action);
    setConfirmed(false);
    setNotice(undefined);
    setSaved(undefined);
    setDetail(undefined);
    try {
      if (action === "history" || action === "next") {
        setPage(undefined);
        const next = await balanceHistory(generation, action === "next" ? page?.cursor : null);
        if (!live()) return;
        setPage(next);
        setSelected(0);
      } else if (action === "compare" && entry) {
        const comparison = await compareBalance(generation, entry);
        if (live()) setDetail(comparison);
      } else if (action === "review" && input) {
        const next = await reviewBalance(input);
        if (!live()) {
          void dismissBalance(generation, next.review).catch(() => {});
          return;
        }
        outstanding.current = next;
        setReview(next);
        setPage(undefined);
        setNotice("balanceVerified");
      } else if (action === "dismiss" && review) {
        await dismissBalance(generation, review.review);
        if (live()) setNotice("balanceDismissed");
      } else if (action === "apply" && review && input) {
        const result = await applyBalance(input, review);
        if (!live()) return;
        setSaved(result);
        setNotice("balanceSaved");
      }
    } catch {
      if (!live()) return;
      if (action === "compare") setPage(undefined);
      setNotice(action === "review" ? "balanceRejected" : action === "apply" ? "balanceUnconfirmed"
        : action === "dismiss" ? "balanceDiscarded" : "balanceUnavailable");
    } finally {
      operation.current = null;
      if (live()) {
        setBusy(undefined);
        if (action === "dismiss" || action === "apply") {
          setReview(undefined);
          setRaw("");
        }
      }
    }
  }

  function toggle() {
    if (review || operation.current || !live()) return;
    setOpen(!open);
    if (!open) {
      void run("history");
    } else {
      setRaw("");
      setPage(undefined);
      setDetail(undefined);
      setSaved(undefined);
      setNotice(undefined);
      trigger.current?.focus();
    }
  }
  if (inbox) return <FleetSubscriptionInbox generation={generation} epoch={epoch} owned={access.current}
    onClose={() => {
      if (!access.current()) return;
      returning.current = true;
      setInbox(null);
      void run("history");
    }} renderSummary={(value) => <SummaryView value={value} />} />;
  const message = notice && t("orchestration." + notice as `orchestration.${Notice}`);
  return <section className="space-y-2">
    <Button ref={trigger} aria-expanded={open} disabled={!!review || !!busy} onClick={toggle} data-testid="usage-balance-open">
      {t(open ? "orchestration.balanceClose" : "orchestration.balanceOpen")}
    </Button>
    {open && <div className="space-y-2 rounded border border-[var(--taomni-card-border)] p-3">
      <p>{t("orchestration.balanceHint")}</p>
      {notice && <p data-testid="usage-balance-status" role={["balanceSaved", "balanceVerified", "balanceDismissed"].includes(notice)
        ? "status" : "alert"}>{message}</p>}
      {!review && <>
        <div className="flex flex-wrap items-center gap-2">
          <Button ref={refresh} busy={busy === "history"} disabled={!!busy} onClick={() => void run("history")}
            data-testid="usage-balance-refresh">{t("orchestration.balanceRefresh")}</Button>
          {enabled && <Button ref={inboxButton} disabled={!!busy || !!raw} data-testid="usage-balance-inbox"
            onClick={() => {
              if (!live() || !access.current() || raw || operation.current) return;
              setSaved(undefined);
              setNotice(undefined);
              setDetail(undefined);
              setPage(undefined);
              setInbox(access.key);
            }}>{t("orchestration.reportInboxOpen")}</Button>}
          {enabled && !!raw && <p>{t("orchestration.reportInboxClear")}</p>}
          {(page?.cursor || busy === "next") && <Button data-testid="usage-balance-next" disabled={!!busy}
            busy={busy === "next"} onClick={() => void run("next")}>{t("orchestration.billNext")}</Button>}
        </div>
        {page && <div className="space-y-2" data-testid="usage-balance-history">
          {!!page.unverified && <p role="alert">{t("orchestration.balanceUnverified", { count: page.unverified })}</p>}
          {!page.items.length && !page.unverified && <p role="status">{t("orchestration.balanceEmpty")}</p>}
          {entry && <>
            <label className="block">
              {t("orchestration.balanceCycle")}
              <select data-testid="usage-balance-period" className="taomni-input w-full" value={selected} disabled={!!busy}
                onChange={(e) => { setSelected(Number(e.target.value)); setDetail(undefined); }}>
                {page.items.map((row, i) => <option value={i} key={row.cycleRef}>
                  {row.provider} · {row.accountAlias} · {row.planId} · {utc(row.cycleStartMs)}
                </option>)}
              </select>
            </label>
            <Amounts value={entry} />
            <Button ref={scan.start} data-testid="usage-balance-compare" busy={busy === "compare" || scan.busy}
              disabled={!!busy || scan.active} onClick={() => scan.enabled ? void scan.compare() : void run("compare")}>
              {t("orchestration.balanceCompare")}
            </Button>
            {scan.controls}
            {comparison && <Comparison entry={entry} detail={comparison} />}
          </>}
        </div>}
        {saved && <SummaryView value={saved} />}
        <label className="block">
          {t("orchestration.balanceInput")}
          <textarea className="taomni-input taomni-mono w-full" rows={3} spellCheck={false}
            ref={field} autoComplete="off" value={raw} disabled={!!busy} aria-invalid={invalid}
            aria-describedby={hint} maxLength={16385} data-testid="usage-balance-input"
            onChange={(event) => { setRaw(event.target.value); setSaved(undefined); setNotice(undefined); }}
            onKeyDown={(event) => {
              if (event.key !== "Escape" || event.repeat || event.nativeEvent.isComposing || event.keyCode === 229) return;
              if (raw) { event.stopPropagation(); setRaw(""); setNotice(undefined); }
            }} />
        </label>
        <p id={hint} className={invalid ? "text-[var(--taomni-danger)]" : "text-[var(--taomni-text-muted)]"}>
          {t(invalid ? "orchestration.balanceInvalid" : "orchestration.balancePaste")}
        </p>
        <Button data-testid="usage-balance-review" busy={busy === "review"} disabled={!!busy || !input}
          onClick={() => void run("review")}>{t("orchestration.balanceReview")}</Button>
      </>}
      {review && <>
        <SummaryView value={review.summary} />
        <p>{t("orchestration.batchExpires", { time: new Date(review.expiresAtMs).toLocaleTimeString() })}</p>
        <label className="flex min-h-6 items-center gap-2">
          <input type="checkbox" className="taomni-checkbox" data-testid="usage-balance-confirm" checked={confirmed}
            disabled={!!busy} onChange={(e) => setConfirmed(e.target.checked)} />
          {t("orchestration.balanceConsent")}
        </label>
        <div className="flex flex-wrap gap-2">
          <Button ref={dismiss} data-testid="usage-balance-dismiss" busy={busy === "dismiss"} disabled={!!busy}
            onClick={() => void run("dismiss")}>{t("orchestration.batchCancel")}</Button>
          <Button data-testid="usage-balance-apply" busy={busy === "apply"} disabled={!!busy || !confirmed}
            onClick={() => void run("apply")}>{t("orchestration.balanceApply")}</Button>
        </div>
      </>}
    </div>}
  </section>;
}
