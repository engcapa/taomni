import { useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { budgetRequest } from "../../lib/orchestration/budgetRequest";
import {
  cancelIndependent, departures, inspectIndependent, liveSpentEnds, originalPayers, type Retirement, type IndependentAccount, type IndependentChoice,
  type IndependentEvidence, type IndependentRoute, type IndependentTarget,
} from "../../lib/orchestration/independentPeriods";
import { PERIOD_LIMIT, type PeriodProgress } from "../../lib/orchestration/periodScan";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import type { IndependentOwner } from "./useIndependentOwner";
import { Button } from "../ui/Button";
import { eligibleForRebuild } from "../../lib/orchestration/restrictedRenewal";
import { retiringMember, retirementSummary } from "./retiringMembers";
import { FleetRestrictedRenewal } from "./FleetRestrictedRenewal";
import type { SubmitRestricted } from "./useRestrictedSubmission";
import { FleetIndependentLimit } from "./FleetIndependentLimit";
import { useDeadline } from "./FleetApproval";
import { completeBudgetPeriod, usd, type Budget } from "./budgetPeriod";

export type IndependentDestination = {
  route: IndependentRoute;
  ownerKey: string;
  budget: Budget;
};

type Props = {
  target: IndependentTarget;
  generation: string;
  owner: IndependentOwner;
  onOpen: (next: IndependentDestination) => void;
  budget: Budget;
  submitRestricted: SubmitRestricted;
};

type Choice = IndependentChoice & { asOfMs: number; validUntilMs: number };
type State = { phase: "busy" | "paused"; progress?: PeriodProgress; choice?: Choice; previous?: string; retire?: Retirement }
  | { phase: "compared"; progress: PeriodProgress; evidence: IndependentEvidence; selected?: string; limitAccount?: string; rebuild?: boolean; subset?: boolean }
  | { phase: "absent" | "limit"; turns: number }
  | { phase: "error" | "stopped" };

async function readBudget(expected: Pick<IndependentRoute, "scopeKey" | "renewalReview" | "resetAtMs">) {
  const { scopeKey, renewalReview, resetAtMs } = expected;
  const { ok, result } = await budgetRequest<Budget>("budget.status", { scopeKey });
  if (!ok || !result || !completeBudgetPeriod(result, scopeKey) || result.renewalReview !== renewalReview
    || result.resetAtMs !== resetAtMs || result.reservedNano !== "0" || result.unknownNano !== "0"
    || result.actorRecoveryRequired || result.previousPeriodUnresolved || result.carryReview) throw new Error();
  return result;
}

const detail = {
  expiredUnused: "orchestration.directLapsed",
  eligible: "orchestration.independentEligible",
  ended: "orchestration.independentEnded",
  current: "orchestration.independentCurrent",
  gap: "orchestration.independentGap",
  ambiguous: "orchestration.independentAmbiguous",
  frozen: "orchestration.independentFrozen",
  mismatch: "orchestration.independentMismatch",
  missing: "orchestration.independentMissing",
  running: "orchestration.independentRunning",
} as const;
const utc = (n: number) => new Date(n).toISOString();

function History({ evidence, selected, onChoose, onLimit }: {
  evidence: IndependentEvidence; selected?: string; onChoose: (reference?: string) => void;
  onLimit?: (account: IndependentAccount) => void;
}) {
  const t = useT();
  const leaving = departures(evidence);
  return <div className="space-y-2 tabular-nums" data-testid="fleet-independent-result">
    {evidence.exhaustedPayers && <div data-testid="fleet-exhausted-payers" role="status" className="space-y-1">
      {evidence.exhaustedPayers.map((payer) => <p key={payer.accountAlias}>
        {t("orchestration.exhaustedPayer", {
          account: payer.accountAlias, amount: usd(payer.limitNano), end: utc(payer.resetAtMs),
        })}
      </p>)}
    </div>}
    {evidence.expiredPayers ? <div data-testid="fleet-expired-payers" className="space-y-1">
      <p role="status">{t(evidence.expiredRoster ? "orchestration.expiredRosterVerified" : "orchestration.paidExpiryVerified", {
        paid: evidence.accounts.length, count: evidence.expiredPayers.length, review: evidence.previousFunding!,
      })}</p>
      {evidence.expiredPayers.map((row) => {
        const closed = evidence.endedPayers?.includes(row.accountAlias)
          ? evidence.accounts.find((p) => p.accountAlias === row.accountAlias)?.reports.at(-1) : undefined;
        return <p key={row.accountAlias}>{closed ? t("orchestration.endedPayerDates", {
          account: row.accountAlias, end: utc(row.resetAtMs), signed: utc(closed.endMs),
        }) : t("orchestration.paidExpiryAccount", { account: row.accountAlias, end: utc(row.resetAtMs) })}</p>;
      })}
    </div> : null}
    {leaving ? <div data-testid="fleet-unused-evidence" className="space-y-1">
      <p role="status">{retirementSummary(t, evidence)}</p>
      {evidence.lapsedAccounts && <p data-testid="fleet-lapsed-exclusion">{t("orchestration.lapsedLimit")}</p>}
      {evidence.inactiveAccounts && <p data-testid="fleet-inactive-exclusion">{t("orchestration.inactiveLimit")}</p>}
      {leaving.map((account) => <p key={account.accountAlias}>
        {retiringMember(t, account, utc(account.resetAtMs))}
      </p>)}
    </div> : evidence.expiredPayers ? null : evidence.payerHistory ? <p role="status" data-testid="fleet-limited-original-group">
      {t("orchestration.limitedGroupVerified", {
        review: evidence.previousFunding!, count: evidence.payerHistory.length,
      })}
    </p> : evidence.previousFunding ? <p role="status">{t("orchestration.limitedPriorVerified", {
      review: evidence.previousFunding,
    })}</p> : <p role="status">{t(evidence.gap ? "orchestration.independentGap" : evidence.allCurrent
      ? "orchestration.independentTogether" : "orchestration.independentSeparate", { time: utc(evidence.asOfMs) })}</p>}
    {evidence.priorUsage && <p data-testid="fleet-limited-earlier">{t("orchestration.limitedEarlier", {
      amount: usd(evidence.priorUsage.settledNano), turns: evidence.priorUsage.turns, periods: evidence.priorUsage.periods,
    })}</p>}
    {evidence.frozen && <p>{t("orchestration.independentFrozen")}</p>}
    {evidence.ambiguous && <p>{t("orchestration.independentAmbiguous")}</p>}
    {!evidence.previousFunding && <p>{t("orchestration.independentRunLimit")}</p>}
    <ol tabIndex={0} className="max-h-72 space-y-2 overflow-y-auto" aria-label={t("orchestration.independentRead")}>
      {evidence.accounts.map((row, index) => {
        const earlier = evidence.payerHistory?.[index].earlier;
        const money = (n: string) => row.currency + " " + usd(n);
        return <li key={row.accountAlias} className="space-y-1 border-t border-[var(--taomni-card-border)] py-2">
          <p className="font-medium">{t("orchestration.periodSourcesIdentity", {
            provider: row.provider, issuer: row.issuerAlias, account: row.accountAlias,
          })}</p>
          {evidence.payerHistory && <p>{earlier ? t("orchestration.limitedEarlier", {
            amount: usd(earlier.settledNano), turns: earlier.turns, periods: earlier.periods,
          }) : t("orchestration.limitedGroupFirst")}</p>}
          {row.reports.map((r, i) => {
            const billed = evidence.comparison.windows.find((w) => w.accountAlias === row.accountAlias && w.startMs === r.startMs);
            return <div key={r.startMs} className="space-y-1">
              {i > 0 && row.reports[i - 1].endMs < r.startMs && <p>{t("orchestration.independentInterval", {
                start: utc(row.reports[i - 1].endMs), end: utc(r.startMs),
              })}</p>}
              <p>{t("orchestration.windowsDates", { plan: row.planId, version: r.revision, start: utc(r.startMs), end: utc(r.endMs) })}</p>
              <p>{t("orchestration.windowsSigned", { time: utc(r.observedAtMs), used: money(r.usedNano), left: money(r.remainingNano) })}</p>
              <p>{billed ? t("orchestration.localPeriodBilled", { count: billed.turns, net: money(billed.netNano),
                covered: money(billed.throughReportNano), held: billed.held }) : t("orchestration.independentOther")}</p>
            </div>;
          })}
          <p>{t(detail[row.state])}</p>
          {onLimit && row.current && ["missing", "running", "mismatch", "expiredUnused"].includes(row.state) &&
            <Button data-testid={`fleet-direct-open-${index + 1}`} onClick={() => onLimit(row)}>
              {t(row.state === "expiredUnused" ? "orchestration.directExpiredOpen"
                : row.state === "missing" ? "orchestration.directStart" : "orchestration.directInspect")}
            </Button>}
          {row.reference && <label className="flex min-h-6 items-start gap-2">
            <input type="checkbox" className="taomni-checkbox" data-testid={`fleet-independent-choice-${index + 1}`}
              checked={selected === row.reference} onChange={(e) => onChoose(e.target.checked ? row.reference : undefined)} />
            {t("orchestration.independentConsent", { account: row.accountAlias })}
          </label>}
        </li>;
      })}
    </ol>
  </div>;
}

function deadline(state?: State) {
  // Selection reuses the whole comparison, even before its first page arrives.
  if (state?.phase === "busy" || state?.phase === "paused") return state.choice?.validUntilMs ?? state.progress?.expiresAtMs;
  if (state?.phase !== "compared") return;
  const ends = state.evidence.accounts.filter((a) => a.current).map((a) => a.reports.at(-1)!.endMs);
  const unused = departures(state.evidence)?.filter((a) => !a.lapsed).map((a) => a.resetAtMs);
  const spent = liveSpentEnds(state.evidence);
  return Math.min(state.progress.expiresAtMs, ...ends, ...spent, ...(unused ?? []));
}

function permitsExpiredRoster(caps: readonly string[]) {
  return ["ExpiredRoster", "Group", "Subset", "Unused", "Inactive", "Lapsed", "Mixed", "ExpiredPayers",
    "Continuation", "Renewal"].every((key) => caps.includes("billing.restricted" + key));
}

// The parent keys this control by the source budget and the active form.
// An unrelated edit or subscription change discards an outstanding choice.
export function FleetIndependentPeriods(props: Props) {
  const { generation, owner, target, onOpen } = props;
  const t = useT();
  const [state, setState] = useState<State>();
  const [ended, setEnded] = useState(false);
  const version = useRef(0);
  const ticket = useRef<string | null>(null);
  const loading = useRef(false);
  const restore = useRef(false);
  const opener = useRef<HTMLButtonElement>(null);
  const recheck = useRef<HTMLButtonElement>(null);
  const unused = useRef<HTMLButtonElement>(null);
  const inactive = useRef<HTMLButtonElement>(null);
  const lapsed = useRef<HTMLButtonElement>(null);
  const paidExpiry = useRef<HTMLButtonElement>(null);
  const roster = useRef<HTMLButtonElement>(null);
  const retiring = useRef<Retirement>(false);
  const previousRead = useRef<string | undefined>(undefined);
  const dismiss = useRef<HTMLButtonElement>(null);
  const cutoff = deadline(state);
  const expired = useDeadline(cutoff);
  const busy = !expired && (state?.phase === "busy" || state?.phase === "paused");
  const details = !expired && state?.phase === "compared" ? state : undefined;
  const choice = details?.evidence.accounts.find((row) => row.reference && row.reference === details.selected);
  const progress = busy ? state.progress : undefined;
  const permitsRebuild = fleet((s) => s.capabilities.includes("billing.restrictedRenewal"));
  const continues = fleet((s) => s.capabilities.includes("billing.restrictedContinuation"));
  const prior = props.budget.restrictedFunding;
  const canRetire = fleet((s) => s.capabilities.includes("billing.restrictedUnused"));
  const canExclude = fleet((s) => s.capabilities.includes("billing.restrictedInactive"));
  const voluntary = fleet((s) => s.capabilities.includes("billing.restrictedVoluntaryPayers"));
  const canCloseSpent = fleet((s) => s.capabilities.includes("billing.restrictedExhaustedPayers"));
  const canCheckEnded = fleet((s) => s.capabilities.includes("billing.restrictedEndedPayers"));
  const canCheckExpiry = fleet((s) => s.capabilities.includes("billing.restrictedExpiredPayers"));
  const canCheckRoster = fleet((s) => permitsExpiredRoster(s.capabilities));
  const canExpire = fleet((s) => s.capabilities.includes("billing.restrictedLapsed"));
  const mixed = fleet((s) => s.capabilities.includes("billing.restrictedMixed"));
  const replacement = fleet((s) => s.capabilities.includes("billing.restrictedReplacement"));
  const subsets = fleet((s) => s.capabilities.includes("billing.restrictedSubset"));
  const groups = fleet((s) => s.capabilities.includes("billing.restrictedGroup"));
  const count = groups && prior && Number.isSafeInteger(prior.accounts) && prior.accounts >= 2 && prior.accounts <= 7
    ? prior.accounts : undefined;
  const eligible = permitsRebuild && continues && prior && (prior.accounts === 1 || count !== undefined)
    && prior.resetAtMs === target.resetAtMs && !props.budget.carryReview
    && !props.budget.actorRecoveryRequired && !props.budget.previousPeriodUnresolved ? prior.review : undefined;
  const origin = eligible && JSON.stringify([eligible, count, count && subsets, count && replacement, count && canRetire, count && canExclude, count && canExpire, count && canCheckExpiry, count && mixed, count && canCheckRoster, count && voluntary, count && canCheckEnded, count && canCloseSpent]);
  const allowsRebuild = permitsRebuild && details && (!details.subset || (subsets && (!departures(details.evidence) || mixed)))
    && eligibleForRebuild(details.evidence)
    && (!details.evidence.previousFunding || (details.evidence.previousFunding === eligible
      && originalPayers(details.evidence) === count && (!details.evidence.unusedAccounts || canRetire)
      && (!details.evidence.inactiveAccounts || canExclude)
      && (!details.evidence.expiredPayers || (subsets && canCheckExpiry))
      && (!details.evidence.exhaustedPayers || (subsets && canCloseSpent))
      && (!details.evidence.endedPayers || (canCheckEnded && ended))
      && (!details.evidence.expiredRoster || canCheckRoster)
      && (!details.evidence.lapsedAccounts || canExpire)));
  const permitsLimit = fleet((s) => s.capabilities.includes("billing.independentLimit"));
  const personal = permitsLimit && details?.evidence.accounts.find((a) => a.accountAlias === details.limitAccount);
  const available = permitsLimit && details && !details.evidence.previousFunding && !details.evidence.gap && !details.evidence.frozen
    && !details.evidence.ambiguous && !details.evidence.allCurrent;

  function release() {
    version.current++;
    loading.current = false;
    const active = ticket.current;
    ticket.current = null;
    if (active) void cancelIndependent(generation, active).catch(() => {});
  }

  function expireComparison() {
    release();
    restore.current = true;
    // Erase the evidence, even if the wall clock later moves backwards.
    setState({ phase: "error" });
  }

  const comparedAt = state?.phase === "compared" ? state.evidence.asOfMs
    : state?.phase === "busy" || state?.phase === "paused" ? state.choice?.asOfMs : undefined;

  function checkComparison(since = comparedAt) {
    if (!owner.current()) return false;
    const now = Date.now();
    if ((cutoff !== undefined && now >= cutoff) || (since !== undefined && now < since)) {
      expireComparison();
      return false;
    }
    return true;
  }

  function stop() {
    release();
    restore.current = true;
    setState({ phase: "stopped" });
  }

  useLayoutEffect(() => release, [generation, owner.key]);
  useLayoutEffect(() => {
    if (!eligible || !canCheckEnded || !canCheckExpiry || !subsets) setEnded(false);
  }, [eligible, canCheckEnded, canCheckExpiry, subsets]);
  useLayoutEffect(() => {
    if (previousRead.current && previousRead.current !== origin) {
      previousRead.current = undefined;
      stop();
    }
  }, [origin]);
  useLayoutEffect(() => {
    if (expired) expireComparison();
    const link = retiring.current === "expiredRoster" ? roster.current
      : retiring.current === "paidExpiry" ? paidExpiry.current : retiring.current === "lapsed" ? lapsed.current
      : retiring.current === "inactive" ? inactive.current : retiring.current ? unused.current : recheck.current;
    const node = busy ? dismiss.current : previousRead.current ? link : opener.current;
    if (node?.isConnected && (restore.current || (state && node.ownerDocument.activeElement === node.ownerDocument.body))) {
      restore.current = false;
      node.focus({ preventScroll: true });
    }
  }, [state, expired, busy]);

  async function check(resume?: PeriodProgress, account?: IndependentAccount, original?: string, removeUnused: Retirement = false) {
    if (loading.current || !owner.current()) return;
    if ((resume || account) && !checkComparison()) return;
    if (resume && (expired || state?.phase !== "paused" || ticket.current !== resume.ticket)) return;
    if (account && (!details || account !== choice || ticket.current !== details.progress.ticket)) return;
    const selecting = account && details ? {
      account, progress: details.progress, asOfMs: details.evidence.asOfMs, validUntilMs: cutoff!,
    }
      : resume && state?.phase === "paused" ? state.choice : undefined;
    const previous = resume && state?.phase === "paused" ? state.previous : original;
    const retire = resume && state?.phase === "paused" ? state.retire ?? false : removeUnused;
    const withEnded = ended && (retire === "expiredRoster" || retire === "paidExpiry");
    if (withEnded && (!canCheckEnded || !fleet.getState().capabilities.includes("billing.restrictedEndedPayers"))) return;
    const permitted = retire === "expiredRoster" ? canCheckRoster && (count ?? 0) >= 3
      : retire === "paidExpiry" ? canCheckExpiry && subsets : retire === "lapsed" ? canExpire : retire === "inactive" ? canExclude : canRetire;
    if ((previous && (selecting || previous !== eligible)) || (retire && (!count || !previous || !permitted))) return;
    if (!resume && !account) {
      release();
      previousRead.current = previous ? origin : undefined;
      retiring.current = retire;
    }
    const stamp = ++version.current;
    const current = () => version.current === stamp && owner.current()
      && (!withEnded || fleet.getState().capabilities.includes("billing.restrictedEndedPayers"))
      && (!previous || (fleet.getState().capabilities.includes("billing.restrictedContinuation")
        && (!count || fleet.getState().capabilities.includes("billing.restrictedGroup"))
        && (retire !== "paidExpiry" || fleet.getState().capabilities.includes("billing.restrictedSubset"))
        && (!retire || (retire === "expiredRoster" && permitsExpiredRoster(fleet.getState().capabilities))
          || (retire !== "expiredRoster" && fleet.getState().capabilities.includes(retire === "paidExpiry" ? "billing.restrictedExpiredPayers" : retire === "lapsed" ? "billing.restrictedLapsed" : retire === "inactive"
          ? "billing.restrictedInactive" : "billing.restrictedUnused")))));
    loading.current = true;
    let cursor = resume;
    setState({ phase: "busy", progress: resume, choice: selecting, previous, retire });
    try {
      for (;;) {
        const reply = await inspectIndependent(generation, target, cursor, selecting, previous, previous ? count : undefined, retire, withEnded);
        if (!current()) {
          // Both advance and select retain the ticket owned by release().
          if (!cursor && !selecting && "progress" in reply) {
            void cancelIndependent(generation, reply.progress.ticket).catch(() => {});
          }
          return;
        }
        if (!("progress" in reply)) {
          ticket.current = null;
          setState({ phase: reply.status, turns: reply.turns });
          return;
        }
        // Core has consumed the selection ticket before either budget read.
        ticket.current = reply.status === "selected" ? null : reply.progress.ticket;
        if (selecting && !checkComparison()) return;
        if (reply.status === "compared") {
          if (reply.evidence.exhaustedPayers
            && (!canCloseSpent || !fleet.getState().capabilities.includes("billing.restrictedExhaustedPayers"))) throw new Error();
          if (!reply.evidence.accounts.some((row) => row.reference)) ticket.current = null;
          setState({ phase: "compared", progress: reply.progress, evidence: reply.evidence });
          return;
        }
        if (reply.status === "selected") {
          if (!selecting || reply.asOfMs < selecting.asOfMs) {
            expireComparison();
            return;
          }
          const budget = await readBudget(reply.route);
          if (!current() || !checkComparison(reply.asOfMs)) return;
          await readBudget(target);
          if (!current() || !checkComparison(reply.asOfMs)) return;
          onOpen({ route: reply.route, budget, ownerKey: owner.key });
          return;
        }
        if (!cursor && reply.progress.turns > 128) {
          setState({ phase: "paused", progress: reply.progress, choice: selecting, previous, retire });
          return;
        }
        cursor = reply.progress;
        setState({ phase: "busy", progress: cursor, choice: selecting, previous, retire });
      }
    } catch {
      if (current()) {
        release();
        setState({ phase: "error" });
      }
    } finally {
      if (stamp === version.current) loading.current = false;
    }
  }

  if (details?.rebuild && allowsRebuild) {
    return <div className="space-y-2 break-words">
      <History evidence={details.evidence} onChoose={() => {}} />
      <FleetRestrictedRenewal replacement={replacement} voluntary={voluntary} subset={details.subset} key={details.progress.ticket} generation={generation} source={target}
        checkComparison={checkComparison} prior={props.budget} turns={details.progress.turns} evidence={details.evidence}
        live={() => owner.current() && fleet.getState().capabilities.includes("billing.restrictedRenewal")
          && (!details.evidence.previousFunding || fleet.getState().capabilities.includes("billing.restrictedContinuation"))
          && (!details.evidence.payerHistory || fleet.getState().capabilities.includes("billing.restrictedGroup"))
          && (!details.subset || fleet.getState().capabilities.includes("billing.restrictedSubset"))
          && (!details.subset || !departures(details.evidence) || fleet.getState().capabilities.includes("billing.restrictedMixed"))
          && (!details.evidence.unusedAccounts || fleet.getState().capabilities.includes("billing.restrictedUnused"))
          && (!details.evidence.inactiveAccounts || fleet.getState().capabilities.includes("billing.restrictedInactive"))
          && (!details.evidence.expiredPayers || fleet.getState().capabilities.includes("billing.restrictedExpiredPayers"))
          && (!voluntary || !details.evidence.expiredPayers || fleet.getState().capabilities.includes("billing.restrictedVoluntaryPayers"))
          && (!details.evidence.exhaustedPayers || fleet.getState().capabilities.includes("billing.restrictedExhaustedPayers"))
          && (!details.evidence.endedPayers || fleet.getState().capabilities.includes("billing.restrictedEndedPayers"))
          && (!details.evidence.expiredRoster || permitsExpiredRoster(fleet.getState().capabilities))
          && (!details.evidence.lapsedAccounts || fleet.getState().capabilities.includes("billing.restrictedLapsed"))}
        close={() => { release(); restore.current = true; setState(undefined); }} submitRestricted={props.submitRestricted} />
    </div>;
  }
  if (details && personal) {
    return <FleetIndependentLimit key={details.progress.ticket + personal.accountAlias}
      live={() => owner.current() && fleet.getState().capabilities.includes("billing.independentLimit")}
      checkComparison={checkComparison} generation={generation} account={personal} turns={details.progress.turns} source={target}
      close={() => { release(); restore.current = true; setState(undefined); opener.current?.focus(); }} />;
  }

  return <div className="space-y-2 break-words" onKeyDown={(e) => {
    if ((!details && !busy) || e.key !== "Escape" || e.repeat || e.nativeEvent.isComposing || e.keyCode === 229) return;
    e.preventDefault();
    e.stopPropagation();
    stop();
  }}>
    <p className="text-[var(--taomni-text-muted)]">{t("orchestration.independentHint")}</p>
    <div className="flex flex-wrap gap-2">
      <Button ref={opener} data-testid="fleet-independent-read" disabled={busy} busy={busy && state.phase === "busy"}
        onClick={() => void check()}>{t("orchestration.independentRead")}</Button>
      {eligible && <Button ref={recheck} data-testid="fleet-limited-recheck" disabled={busy}
        onClick={() => void check(undefined, undefined, eligible)}>
        {count ? t("orchestration.limitedGroupCheck", { count }) : t("orchestration.limitedRecheck")}
      </Button>}
      {eligible && count && canRetire && <Button ref={unused} data-testid="fleet-unused-check" disabled={busy}
        onClick={() => void check(undefined, undefined, eligible, true)}>{t("orchestration.unusedCheck")}</Button>}
      {eligible && count && canCheckExpiry && subsets && canCheckEnded && <label className="flex min-h-6 items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="fleet-ended-payer-option" checked={ended}
          disabled={busy} onChange={(event) => {
            if (busy || !owner.current()) return;
            release();
            setState(undefined);
            setEnded(event.target.checked);
          }} />
        {t("orchestration.endedPayerCheck")}
      </label>}
      {eligible && count && canCheckExpiry && subsets && <Button ref={paidExpiry} data-testid="fleet-expired-payer-check" disabled={busy}
        onClick={() => void check(undefined, undefined, eligible, "paidExpiry")}>{t("orchestration.paidExpiryCheck")}</Button>}
      {eligible && count && count >= 3 && canCheckRoster && <Button ref={roster} data-testid="fleet-expired-roster-check" disabled={busy}
        onClick={() => void check(undefined, undefined, eligible, "expiredRoster")}>{t("orchestration.expiredRosterCheck")}</Button>}
      {eligible && count && canExpire && <Button ref={lapsed} data-testid="fleet-lapsed-check" disabled={busy}
        onClick={() => void check(undefined, undefined, eligible, "lapsed")}>{t("orchestration.lapsedCheck")}</Button>}
      {eligible && count && canExclude && <Button ref={inactive} data-testid="fleet-inactive-check" disabled={busy}
        onClick={() => void check(undefined, undefined, eligible, "inactive")}>{t("orchestration.inactiveCheck")}</Button>}
      {(busy || details) && <Button ref={dismiss} data-testid="fleet-independent-dismiss" onClick={stop}>
        {t(busy ? "orchestration.periodScanStop" : "orchestration.windowsClose")}
      </Button>}
      {busy && state.phase === "paused" && progress && <Button data-testid="fleet-independent-continue"
        onClick={() => void check(progress)}>{t("orchestration.periodScanStart")}</Button>}
    </div>
    {progress && <p role="progressbar" aria-live="polite" data-testid="fleet-independent-progress"
      aria-label={t("orchestration.independentRead")} aria-valuemin={0} aria-valuenow={progress.checked} aria-valuemax={progress.turns}>
      {t("orchestration.periodScanProgress", { checked: progress.checked, turns: progress.turns, limit: PERIOD_LIMIT })}
    </p>}
    {(expired || state?.phase === "error") && <p role="alert" data-testid="fleet-independent-error">{t("orchestration.independentError")}</p>}
    {state?.phase === "stopped" && <p role="status" data-testid="fleet-independent-stopped">{t("orchestration.windowsStopped")}</p>}
    {state?.phase === "limit" && <p role="status" data-testid="fleet-independent-limit">
      {t("orchestration.windowsLimit", { turns: state.turns, limit: PERIOD_LIMIT })}
    </p>}
    {state?.phase === "absent" && <p role="status" data-testid="fleet-independent-absent">{t("orchestration.independentAbsent")}</p>}
    {details && <>
      <History evidence={details.evidence} selected={details.selected}
        onLimit={available ? (row) => {
          if (!checkComparison()) return;
          release();
          setState({ ...details, selected: undefined, limitAccount: row.accountAlias });
        } : undefined}
        onChoose={(selected) => { if (checkComparison()) setState({ ...details, selected }); }} />
      {allowsRebuild && !details.evidence.expiredPayers && !details.evidence.exhaustedPayers && <Button data-testid="fleet-limited-open" onClick={() => {
        if (!checkComparison() || !fleet.getState().capabilities.includes("billing.restrictedRenewal")) return;
        release();
        setState({ ...details, selected: undefined, rebuild: true });
      }}>{t(departures(details.evidence) ? "orchestration.unusedNext" : details.evidence.payerHistory ? "orchestration.limitedGroupNext"
          : details.evidence.previousFunding ? "orchestration.limitedNext" : "orchestration.limitedStart")}</Button>}
      {allowsRebuild && details.evidence.payerHistory && details.evidence.accounts.length > 1 && departures(details.evidence)
        && mixed && subsets && <Button data-testid="fleet-limited-mixed" onClick={() => {
          const available = fleet.getState().capabilities;
          if (!checkComparison() || !available.includes("billing.restrictedMixed") || !available.includes("billing.restrictedSubset")
            || (details.evidence.exhaustedPayers && !available.includes("billing.restrictedExhaustedPayers"))
            || (details.evidence.expiredRoster && !permitsExpiredRoster(available))) return;
          release();
          setState({ ...details, selected: undefined, rebuild: true, subset: true });
        }}>{t(details.evidence.expiredRoster ? "orchestration.expiredRosterNext" : "orchestration.mixedNext")}</Button>}
      {allowsRebuild && details.evidence.payerHistory && !departures(details.evidence) && subsets && <Button data-testid="fleet-limited-subset" onClick={() => {
        if (!checkComparison() || !fleet.getState().capabilities.includes("billing.restrictedSubset")
          || (details.evidence.exhaustedPayers && !fleet.getState().capabilities.includes("billing.restrictedExhaustedPayers"))
          || (details.evidence.expiredPayers && !fleet.getState().capabilities.includes("billing.restrictedExpiredPayers"))) return;
        release();
        setState({ ...details, selected: undefined, rebuild: true, subset: true });
      }}>{t(details.evidence.exhaustedPayers ? "orchestration.exhaustedNext" : details.evidence.expiredPayers ? "orchestration.paidExpiryNext" : "orchestration.limitedSubset")}</Button>}
      {details.evidence.accounts.some((row) => row.reference) && <Button data-testid="fleet-independent-open"
        disabled={!choice} onClick={() => void check(undefined, choice)}>{t("orchestration.independentOpen")}</Button>}
    </>}
  </div>;
}
