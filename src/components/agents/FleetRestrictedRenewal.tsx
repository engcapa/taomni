import { useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import { describePriorReturns } from "./returnTimeline";
import { retiringMember, retirementSummary } from "./retiringMembers";
import { departures, liveSpentEnds, originalPayers, requiredExits, type IndependentEvidence, type IndependentTarget } from "../../lib/orchestration/independentPeriods";
import { maxReviewPeriods, parseReviewDepth, type ReturnInterval } from "../../lib/orchestration/returnPeriods";
import { nanoUsd } from "../../lib/orchestration/nanoUsd";
import type { PeriodProgress } from "../../lib/orchestration/periodScan";
import {
  canReviewReadmission, cancelRestricted, confirmRestricted, inspectRestricted, narrowRestricted, returningAliases,
  type Rebuild, type RestrictedReview,
} from "../../lib/orchestration/restrictedRenewal";
import { FleetReturningAccounts } from "./FleetReturningAccounts";
import { Button } from "../ui/Button";
import { localReset, matchingRenewal, usd, type Budget } from "./budgetPeriod";
import { useDeadline } from "./FleetApproval";

type Props = {
  subset?: boolean;
  voluntary?: boolean;
  replacement?: boolean;
  generation: string;
  source: IndependentTarget;
  prior: Budget;
  turns: number;
  evidence: IndependentEvidence;
  live: () => boolean;
  close: () => void;
  onRenewed: (result?: { id: string; budget: Budget }) => void;
};

type Stage = { step: "input" | "failed" | "sending" | "expired" }
  | { step: "scanning" | "paused"; progress?: PeriodProgress }
  | { step: "review"; selected: Rebuild; offer: RestrictedReview };

const time = (n: number) => new Date(n).toISOString();

export function FleetRestrictedRenewal({ subset, voluntary, replacement, generation, source, prior, evidence, turns, live, close, onRenewed }: Props) {
  const t = useT();
  const [depth, setDepth] = useState("");
  const [interval, setIntervalMode] = useState<ReturnInterval>("strict");
  const retained = interval === "retained";
  const rejoined = interval === "rejoined";
  const repeated = interval === "repeated";
  const absent = interval === "absent";
  const [omitted, setOmitted] = useState<string[]>([]);
  const [leaving, setLeaving] = useState<string[]>([]);
  const [amount, setAmount] = useState("");
  const [date, setDate] = useState("");
  const [stage, setStage] = useState<Stage>({ step: "input" });
  const [checked, setChecked] = useState<string[]>([]);
  const [agree, setAgree] = useState(false);
  const [readmit, setReadmit] = useState<"unused" | "inactive" | "group">();
  // Core advertises voluntary exits even on a healthy, non-expiring
  // roster. The owner's current selection determines which path is open.
  const mayReadmit = !subset && canReviewReadmission(evidence);
  const first = useRef<HTMLInputElement>(null);
  const back = useRef<HTMLButtonElement>(null);
  const anchor = useRef<HTMLInputElement>(null);
  const sequence = useRef(0);
  const active = useRef(false);
  const dialog = useRef<AbortController | null>(null);
  const writing = useRef(false);
  const ticket = useRef<string | undefined>(undefined);
  const started = useRef(false);
  const resetAtMs = localReset(date);
  const limitNano = nanoUsd(amount);
  const draft = stage.step === "input";
  const review = stage.step === "review" ? stage : undefined;
  const offer = review?.offer;
  const progress = "progress" in stage ? stage.progress : undefined;
  const pending = stage.step === "scanning" || stage.step === "sending";
  const until = Math.min(...liveSpentEnds(evidence), ...evidence.accounts.filter((a) => a.current).map((a) => a.reports.at(-1)!.endMs),
    ...(departures(evidence) ?? []).filter((a) => !a.lapsed).map((a) => a.resetAtMs));
  const exitingAccounts = evidence.accounts.map((row) => row.accountAlias).filter((alias) => leaving.includes(alias));
  const mayReplace = subset && replacement && exitingAccounts.length === 1
    && !!evidence.payerHistory && canReviewReadmission(evidence);
  const replacing = mayReplace && (readmit === "inactive" || readmit === "unused");
  const due = evidence.expiredPayers;
  const mandatory = requiredExits(evidence);
  const required = (alias: string) => mandatory.includes(alias);
  const spent = (alias: string) => evidence.exhaustedPayers?.some((p) => p.accountAlias === alias);
  const optionalLimit = evidence.accounts.length - mandatory.length - 1;
  const allowExtra = (!due || !!voluntary) && optionalLimit > 0;
  const extras = exitingAccounts.filter((id) => !required(id));
  const optional = due ? extras : [];
  const allSelected = mandatory.every((id) => leaving.includes(id));
  const selectionReady = (!subset && !mandatory.length) || (subset && !!evidence.payerHistory
    && exitingAccounts.length > 0 && exitingAccounts.length < evidence.accounts.length && allSelected
    && (allowExtra || !extras.length));
  const maxReductions = interval !== "strict" ? maxReviewPeriods : 7 - evidence.accounts.length;
  const depthChoice = readmit === "group" ? parseReviewDepth(interval, depth, evidence.accounts.length) : {};
  const validDepth = depthChoice !== undefined;
  const valid = validDepth && (!readmit || mayReadmit || replacing) && selectionReady && !!limitNano && resetAtMs > Date.now() && resetAtMs <= until;
  const deadline = Math.min(until, offer?.expiresAtMs ?? progress?.expiresAtMs ?? Infinity,
    offer?.validUntilMs ?? Infinity, !draft && Number.isSafeInteger(resetAtMs) ? resetAtMs : Infinity);
  const expired = useDeadline(deadline);
  const choosing = !!review?.selected.readmitGroup && !!offer && !offer.parent && returningAliases(offer).length > 1;
  const ready = !choosing || omitted.length === 0;
  const approved = ready && agree && offer && offer.consents.every((row) => checked.includes(row.reference));

  function current(id: number) {
    return active.current && sequence.current === id && live();
  }

  function revoke() {
    sequence.current++;
    dialog.current?.abort();
    dialog.current = null;
    started.current = false;
    const previous = ticket.current;
    ticket.current = undefined;
    if (previous && !writing.current) void cancelRestricted(generation, previous).catch(() => {});
  }

  function leave() {
    if (writing.current) return;
    revoke();
    close();
  }

  useLayoutEffect(() => {
    active.current = true;
    const hide = () => { if (document.hidden) leave(); };
    document.addEventListener("visibilitychange", hide);
    return () => {
      document.removeEventListener("visibilitychange", hide);
      active.current = false;
      revoke();
    };
  }, []);

  useLayoutEffect(() => {
    if (expired && !writing.current && stage.step !== "expired") {
      revoke();
      setStage({ step: "expired" });
      return;
    }
    (draft ? first : offer ? anchor : back).current?.focus({ preventScroll: true });
  }, [stage.step, expired]);

  useLayoutEffect(() => {
    if (!pending) return;
    const id = sequence.current;
    const timeout = window.setTimeout(() => {
      if (!current(id)) return;
      const submitted = writing.current;
      revoke();
      writing.current = false;
      if (submitted) onRenewed();
      else setStage({ step: "failed" });
    }, 60_000);
    return () => window.clearTimeout(timeout);
  }, [pending]);

  async function inspect(from?: PeriodProgress) {
    if (started.current || expired || !valid || !live() || document.hidden
      || (evidence.previousFunding && (prior.restrictedFunding?.review !== evidence.previousFunding
        || prior.restrictedFunding.accounts !== (originalPayers(evidence) ?? evidence.accounts.length)))
      || (from ? stage.step !== "paused" || ticket.current !== from.ticket : !draft)) return;
    const returning = readmit === "group" ? { readmitGroup: true as const }
      : readmit === "inactive" ? { readmitInactive: true as const }
      : readmit === "unused" ? { readmitUnused: true as const } : {};
    const selected = { ...source, ...returning, terms: { limitNano, resetAtMs }, turns, evidence,
      ...depthChoice,
      ...(subset ? { exitingAccounts } : {}),
      ...(replacing ? { replacePayer: true as const } : {}),
      ...(optional.length ? { voluntaryPayers: optional } : {}) };
    const id = ++sequence.current;
    started.current = true;
    let cursor = from;
    setStage({ step: "scanning", progress: cursor });
    try {
      for (;;) {
        const page = await inspectRestricted(generation, selected, cursor);
        if (!current(id)) {
          // Cleanup owns the cursor's ticket. Only a late first page
          // can introduce a ticket that was unknown when we left.
          if (!cursor) void cancelRestricted(generation, page.progress.ticket).catch(() => {});
          return;
        }
        ticket.current = page.progress.ticket;
        if (page.offer) {
          setStage({ step: "review", offer: page.offer, selected });
          return;
        }
        if (!cursor && page.progress.turns > 128) {
          setStage({ step: "paused", progress: page.progress });
          return;
        }
        cursor = page.progress;
        setStage({ step: "scanning", progress: cursor });
      }
    } catch {
      if (current(id)) {
        revoke();
        setStage({ step: "failed" });
      }
    } finally {
      if (current(id)) started.current = false;
    }
  }

  function omit(names: string[]) {
    revokeDialog();
    setAgree(false);
    setChecked([]);
    setOmitted(names);
  }

  async function narrow(names: string[]) {
    if (!offer || !review || !choosing || ready || started.current || expired || !valid
      || dialog.current || writing.current || document.hidden || !live() || ticket.current !== offer.ticket) return;
    const id = ++sequence.current;
    started.current = true;
    setStage({ step: "scanning", progress: offer });
    try {
      const reduced = await narrowRestricted(generation, review.selected, offer, names);
      // Narrowing preserves the original ticket already owned by revoke().
      if (!current(id)) return;
      setStage({ ...review, offer: reduced });
    } catch {
      if (current(id)) {
        revoke();
        setStage({ step: "failed" });
      }
    } finally {
      if (current(id)) started.current = false;
    }
  }

  function decision(proposal: RestrictedReview) {
    return proposal.consents.map((item, i) => {
      const point = item.type === "readmitInactive" || item.type === "readmit" ? item.original.reduction : undefined;
      const departure = point ? " " + t(point.periods ? "orchestration.limitedPeriodExit" : "orchestration.limitedReturnDate", {
        step: point.stepsBack, close: time(point.closedAtMs), approved: time(point.approvedAtMs),
      }) : "";
      if (item.type === "readmitInactive") {
        const a = item.original;
        const paid = a.earlier;
        return t("orchestration.limitedReadmitPaidDetails", {
          account: a.accountAlias, issuer: a.issuerAlias, provider: a.provider, amount: usd(a.limitNano),
          settled: usd(paid.settledNano), remaining: usd(paid.remainingNano), end: time(a.resetAtMs),
          periods: String(paid.periods), turns: String(paid.turns),
        }) + departure;
      }
      if (item.type === "readmit") {
        const a = item.original;
        return t("orchestration.limitedReadmitDetails", {
          account: a.accountAlias, issuer: a.issuerAlias, provider: a.provider,
          amount: usd(a.limitNano), end: time(a.resetAtMs),
        }) + departure;
      }
      if (item.type === "unused" || item.type === "inactive" || item.type === "lapsed") {
        return retiringMember(t, item.original, time(item.original.resetAtMs));
      }
      const a = evidence.accounts[i];
      const who = { account: a.accountAlias, issuer: a.issuerAlias, provider: a.provider };
      if (item.type === "leave") return t(spent(item.accountAlias) ? "orchestration.exhaustedLeave"
        : required(item.accountAlias) ? "orchestration.paidExpiryLeave" : "orchestration.limitedLeaving", {
        ...who, amount: usd(item.limitNano), end: time(item.resetAtMs), turns: item.turns,
        settled: usd(item.settledNano), remaining: usd(item.remainingNano), prior: usd(item.earlierNano),
        priorTurns: item.earlierTurns, periods: item.earlierPeriods,
      });
      if (item.type === "carry") return t("orchestration.limitedCarry", {
        ...who, amount: usd(item.limitNano), end: time(item.resetAtMs), turns: item.turns,
        settled: usd(item.settledNano), remaining: usd(item.remainingNano), prior: usd(item.earlierNano),
        priorTurns: item.earlierTurns, periods: item.earlierPeriods,
      });
      if (item.type === "continue") return t("orchestration.limitedContinue", {
        ...who, amount: usd(item.limitNano), end: time(item.resetAtMs), turns: item.turns,
        settled: usd(item.settledNano), remaining: usd(item.remainingNano),
      });
      return item.type === "include" ? t("orchestration.limitedInclude", {
        ...who, amount: usd(item.limitNano), end: time(item.resetAtMs),
      }) : t("orchestration.limitedExclude", { ...who, end: time(a.reports.at(-1)!.endMs) });
    });
  }

  const inactiveRows = departures(evidence);
  const earlier = replacing && offer ? t("orchestration.limitedReplacement", {
    leaving: exitingAccounts[0], returning: returningAliases(offer)[0], review: evidence.previousFunding!,
  }) : subset && inactiveRows ? t("orchestration.mixedSummary", {
    count: evidence.accounts.length + inactiveRows.length, skipped: inactiveRows.length, paid: evidence.accounts.length,
    leaving: exitingAccounts.length, remaining: evidence.accounts.length - exitingAccounts.length, review: evidence.previousFunding!,
  }) : inactiveRows ? retirementSummary(t, evidence) : subset ? t("orchestration.limitedReduced", {
    review: evidence.previousFunding!, remaining: evidence.accounts.length - exitingAccounts.length,
    leaving: exitingAccounts.length, count: evidence.accounts.length,
  }) : evidence.payerHistory
    ? t("orchestration.limitedGroupVerified", { review: evidence.previousFunding!, count: evidence.payerHistory.length })
    : evidence.previousFunding ? t("orchestration.limitedPriorVerified", { review: evidence.previousFunding }) : "";
  const exhausted = evidence.exhaustedPayers?.map((payer) => t("orchestration.exhaustedPayer", {
    account: payer.accountAlias, amount: usd(payer.limitNano), end: time(payer.resetAtMs),
  })).join(" ");
  const closed = evidence.endedPayers?.map((alias) => {
    const report = evidence.accounts.find((account) => account.accountAlias === alias)!.reports.at(-1)!;
    return t("orchestration.endedPayerSummary", { account: alias, signed: time(report.endMs) });
  }).join(" ");
  const optionalSummary = optional.length ? t("orchestration.paidVoluntarySummary", {
    count: optional.length, accounts: optional.join(", "),
  }) : "";
  const series = describePriorReturns(t, review?.selected, offer);
  const omittedSummary = offer?.parent
    ? t("orchestration.limitedOmitted", { accounts: omitted.join(", ") }) : "";
  const summary = offer ? t("orchestration.limitedTotal", {
    amount: usd(offer.terms.limitNano), end: time(offer.terms.resetAtMs), run: source.runId,
  }) : "";

  async function apply() {
    if (!review || !offer || !approved || dialog.current || writing.current || expired || !valid
      || !live() || document.hidden || ticket.current !== offer.ticket) return;
    const id = sequence.current;
    const control = new AbortController();
    dialog.current = control;
    try {
      const yes = await confirmAppDialog({
        title: t("orchestration.limitedApply"), confirmLabel: t("orchestration.limitedApply"), danger: true,
        signal: control.signal, message: [summary, earlier, closed, exhausted, optionalSummary, series, omittedSummary, ...decision(offer), t("orchestration.limitedWarning")].filter(Boolean).join("\n\n"),
      });
      if (!yes || !current(id) || document.hidden || control.signal.aborted || Date.now() >= deadline) return;
      writing.current = true;
      setStage({ step: "sending" });
      const result = await confirmRestricted<Budget>(generation, review.selected, offer);
      const restricted = result.budget?.restrictedFunding;
      if (!restricted || restricted.review !== offer.review || restricted.accounts !== offer.consents.filter((c) => c.type !== "exclude" && c.type !== "leave" && c.type !== "unused" && c.type !== "inactive" && c.type !== "lapsed").length
        || !matchingRenewal(result.budget, source.scopeKey, prior, resetAtMs, limitNano)) throw new Error();
      if (current(id)) onRenewed(result);
    } catch {
      if (!current(id)) return;
      if (writing.current) onRenewed();
      else {
        revoke();
        setStage({ step: "failed" });
      }
    } finally {
      if (dialog.current === control) dialog.current = null;
      if (current(id) && writing.current) {
        ticket.current = undefined;
        writing.current = false;
      }
    }
  }

  return <div className="space-y-2 break-words" aria-busy={pending} data-testid="fleet-limited-editor"
    onKeyDown={(e) => {
      if (e.key !== "Escape" || e.repeat || e.nativeEvent.isComposing || e.keyCode === 229) return;
      e.preventDefault();
      e.stopPropagation();
      leave();
    }}>
    <p>{t("orchestration.limitedWarning")}</p>
    {draft && <>
      <label className="block">{t("orchestration.limitedAmount")}
        <input ref={first} data-testid="fleet-limited-amount" className="taomni-input w-full" value={amount}
          inputMode="decimal" onChange={(e) => setAmount(e.target.value)} />
      </label>
      <label className="block">{t("orchestration.directDate")}
        <input data-testid="fleet-limited-end" type="datetime-local" className="taomni-input w-full"
          value={date} onChange={(e) => setDate(e.target.value)} />
      </label>
      {subset && <fieldset data-testid="fleet-limited-selection" className="space-y-1">
        <legend>{t(exhausted ? "orchestration.exhaustedChoose" : due ? "orchestration.paidExpiryChoose" : "orchestration.limitedChooseExits")}</legend>
        {exhausted && <p data-testid="fleet-exhausted-notice">{exhausted}</p>}
        {due && <p data-testid="fleet-expired-payer-notice">{t("orchestration.paidExpiryNotice", {
          count: due.length, payers: due.map((p) => p.accountAlias).join(", "),
        })}</p>}
        {due && allowExtra && <p data-testid="fleet-voluntary-payer-hint">{t("orchestration.paidVoluntaryHint")}</p>}
        {inactiveRows && <p data-testid="fleet-mixed-scope">{t(evidence.expiredRoster ? "orchestration.expiredRosterScope" : "orchestration.mixedScope", {
          paid: evidence.accounts.length, skipped: inactiveRows.length,
        })}</p>}
        {evidence.accounts.map((row, index) => <label key={row.accountAlias} className="flex min-h-6 items-start gap-2">
          <input type="checkbox" className="taomni-checkbox" data-testid={`fleet-limited-exit-${index + 1}`}
            checked={leaving.includes(row.accountAlias)}
            disabled={!required(row.accountAlias) && (!allowExtra || !allSelected
              || (!leaving.includes(row.accountAlias) && extras.length >= optionalLimit))}
            onChange={(e) => {
              const checked = e.target.checked;
              setReadmit(undefined);
              setLeaving((old) => checked ? [...old, row.accountAlias]
                : old.filter((alias) => alias !== row.accountAlias && (!required(row.accountAlias) || required(alias))));
            }} />
          {t(spent(row.accountAlias) ? "orchestration.exhaustedExit"
            : mandatory.length && !required(row.accountAlias) ? allowExtra ? "orchestration.paidVoluntaryExit" : "orchestration.paidExpiryKeep"
            : "orchestration.limitedExit", { provider: row.provider, account: row.accountAlias, issuer: row.issuerAlias })}
        </label>)}
      </fieldset>}
      {mayReplace && <p data-testid="fleet-limited-replace" role="status">
        {t("orchestration.limitedReplacementHint", { leaving: exitingAccounts[0] })}
      </p>}
      {(mayReadmit || mayReplace) && <label className="flex items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="fleet-limited-readmit"
          disabled={!!readmit && readmit !== "unused"} checked={readmit === "unused"}
          onChange={(e) => setReadmit(e.target.checked ? "unused" : undefined)} />
        <span>{t("orchestration.limitedReadmit")}</span>
      </label>}
      {(mayReadmit || mayReplace) && <label className="flex items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="fleet-limited-readmit-paid"
          disabled={!!readmit && readmit !== "inactive"} checked={readmit === "inactive"}
          onChange={(e) => setReadmit(e.target.checked ? "inactive" : undefined)} />
        <span>{t("orchestration.limitedReadmitPaid")}</span>
      </label>}
      {mayReadmit && evidence.accounts.length <= 5 && <label className="flex items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="fleet-limited-readmit-group"
          disabled={!!readmit && (readmit !== "group" || absent)} checked={readmit === "group" && !absent}
          onChange={(e) => {
            setDepth("");
            setIntervalMode("strict");
            setReadmit(e.target.checked ? "group" : undefined);
          }} />
        <span>{t("orchestration.limitedReadmitGroup")}</span>
      </label>}
      {mayReadmit && <label className="flex min-h-6 items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="fleet-return-absent"
          disabled={!!readmit && !absent} checked={absent}
          onChange={(e) => {
            setDepth("");
            setIntervalMode(e.target.checked ? "absent" : "strict");
            setReadmit(e.target.checked ? "group" : undefined);
          }} />
        <span>{t("orchestration.limitedAbsentChoice")}</span>
      </label>}
      {readmit === "group" && !absent && <label className="flex min-h-6 items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="fleet-return-retained" checked={retained}
          onChange={(e) => { setIntervalMode(e.target.checked ? "retained" : "strict"); setDepth(""); }} />
        <span>{t("orchestration.limitedPeriodChoice")}</span>
      </label>}
      {readmit === "group" && !absent && evidence.accounts.length > 1 && <label className="flex min-h-6 items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="fleet-return-rejoined" checked={rejoined}
          onChange={(e) => { setIntervalMode(e.target.checked ? "rejoined" : "strict"); setDepth(""); }} />
        <span>{t("orchestration.limitedRejoinedChoice")}</span>
      </label>}
      {readmit === "group" && !absent && evidence.accounts.length > 1 && <label className="flex min-h-6 items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="fleet-return-repeated" checked={repeated}
          onChange={(e) => { setIntervalMode(e.target.checked ? "repeated" : "strict"); setDepth(""); }} />
        <span>{t("orchestration.limitedRepeatedChoice")}</span>
      </label>}
      {readmit === "group" && <label className="block">
        {t(absent ? "orchestration.limitedAbsentDepth" : repeated ? "orchestration.limitedRepeatedDepth"
          : rejoined ? "orchestration.limitedRejoinedDepth" : retained ? "orchestration.limitedPeriodDepth"
          : "orchestration.limitedReductionDepth", { max: maxReductions })}
        <input data-testid="fleet-return-depth" inputMode="numeric" className="taomni-input w-full"
          autoComplete="off" spellCheck={false} aria-invalid={!validDepth} value={depth} onChange={(e) => setDepth(e.target.value)} />
        {!validDepth && <span role="alert">{t(absent ? "orchestration.limitedAbsentInvalid"
          : repeated ? "orchestration.limitedRepeatedInvalid" : interval !== "strict" ? "orchestration.limitedPeriodInvalid"
          : "orchestration.limitedReductionInvalid", { max: maxReductions })}</span>}
      </label>}
      <p data-testid="fleet-limited-hint">{t("orchestration.limitedHint", { time: time(until) })}</p>
      <Button disabled={!valid || expired} data-testid="fleet-limited-review"
        onClick={() => void inspect()}>{t("orchestration.limitedReview")}</Button>
    </>}
    {pending && <p role="status">{t("orchestration.directChecking")}</p>}
    {progress && <p role="progressbar" aria-label={t("orchestration.limitedReview")}
      aria-valuemin={0} aria-valuenow={progress.checked} aria-valuemax={turns} data-testid="fleet-limited-progress">
      {t("orchestration.directProgress", { count: progress.checked, total: turns })}
    </p>}
    {stage.step === "paused" && <Button data-testid="fleet-limited-continue"
      onClick={() => void inspect(progress)}>{t("orchestration.periodScanStart")}</Button>}
    {offer && <>
      <p role="status" data-testid="fleet-limited-summary">{summary}</p>
      {(subset || departures(evidence)) && <p data-testid="fleet-limited-reduced">{earlier}</p>}
      {exhausted && <p data-testid="fleet-exhausted-summary">{exhausted}</p>}
      {closed && <p data-testid="fleet-ended-payer-summary">{closed}</p>}
      {optionalSummary && <p data-testid="fleet-voluntary-payer-summary">{optionalSummary}</p>}
      {series && <p data-testid="fleet-return-series">{series}</p>}
      {choosing && <FleetReturningAccounts offer={offer} omitted={omitted} change={omit}
        review={(names) => void narrow(names)} />}
      {omittedSummary && <p data-testid="fleet-omitted-returns">{omittedSummary}</p>}
      {ready && decision(offer).map((text, i) => {
        const key = offer.consents[i].reference;
        return <label className="flex min-h-6 items-start gap-2" key={key}>
          <input type="checkbox" ref={i === 0 ? anchor : undefined} className="taomni-checkbox"
            data-testid={`fleet-limited-member-${i + 1}`} checked={checked.includes(key)} onChange={(e) => {
              const include = e.target.checked;
              revokeDialog();
              setAgree(false);
              setChecked((rows) => include ? [...rows, key] : rows.filter((v) => v !== key));
            }} />
          {text}
        </label>;
      })}
      <label className="flex min-h-6 items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="fleet-limited-agree"
          disabled={!ready || checked.length !== offer.consents.length} checked={agree}
          onChange={(e) => { revokeDialog(); setAgree(e.target.checked); }} />
        {t("orchestration.limitedAgree")}
      </label>
      <Button data-testid="fleet-limited-apply" disabled={!approved || expired} onClick={() => void apply()}>
        {t("orchestration.limitedApply")}
      </Button>
    </>}
    {stage.step === "failed" && <p role="alert" data-testid="fleet-limited-error">{t(interval !== "strict" ? "orchestration.limitedPeriodFailed" : readmit === "group"
      ? "orchestration.limitedReadmitGroupFailed" : readmit ? "orchestration.limitedReadmitFailed" : "orchestration.limitedFailed")}</p>}
    {stage.step === "expired" && <p role="alert">{t("orchestration.directExpired")}</p>}
    <Button ref={back} data-testid="fleet-limited-close" disabled={writing.current}
      onClick={leave}>{t("orchestration.directReturn")}</Button>
  </div>;

  function revokeDialog() {
    dialog.current?.abort();
    dialog.current = null;
  }
}
