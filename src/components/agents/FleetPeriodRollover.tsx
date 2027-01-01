import { useEffectEvent, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { getLocale, useT } from "../../lib/i18n";
import type { BillingProvider } from "../../lib/orchestration/billingProvider";
import { cancelPeriod, PERIOD_LIMIT, type PeriodProgress, type PeriodRequest } from "../../lib/orchestration/periodScan";
import {
  accountProvider, allRunsProvider, inspectRollover, localDecision, validLocalTerms, type LocalOffer, type LocalTerms,
} from "../../lib/orchestration/periodRollover";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { observePeriodAuthority, type PeriodAuthority } from "./periodAuthority";
import { FleetSharedCycles } from "./FleetSharedCycles";
import { FleetLoginRotations } from "./FleetLoginRotations";
import { useDeadline } from "./FleetApproval";
import { usd, type Budget } from "./budgetPeriod";

type Ready = {
  phase: "ready"; authority: PeriodAuthority; progress: PeriodProgress; offer: LocalOffer; approved: string[];
  carry: boolean; allRuns: boolean; allProjects: boolean; allRotations: boolean; includeSharedCycles: boolean;
};
type State = Ready
  | { phase: "checking" | "paused"; progress?: PeriodProgress }
  | { phase: "limit"; turns: number }
  | { phase: "failed" | "stale" | "absent" };

type Props = {
  target?: PeriodRequest;
  generation: string;
  epoch: number;
  budget?: Budget;
  limitNano: string;
  resetAtMs: number;
  disabled: boolean;
  onStart: () => void;
  onChange: () => void;
};

function enabled(owner: ReturnType<typeof fleet.getState>, generation: string, trigger: boolean, account: boolean, shared: boolean) {
  return owner.connected && owner.windowLabel === "main" && owner.generation === generation
    && (!trigger || owner.capabilities.includes("billing.triggerBoundary"))
    && (!account || owner.capabilities.includes("billing.accountRollover"))
    && (!shared || owner.capabilities.includes("billing.accountRunsRollover"))
    && ["billing.boundary", "billing.sharedBoundary", "billing.turnBoundary", "billing.periodScan", "billing.periodRollover"]
      .every((name) => owner.capabilities.includes(name));
}

function projectAccess(owner: ReturnType<typeof fleet.getState>, anchor?: string) {
  return anchor && !owner.loading && owner.capabilities.includes("billing.accountProjectsRollover")
    && owner.runs.some((row) => row.id === anchor && row.state === "active")
    ? owner.subscriptionId : undefined;
}

const utc = (n: number) => new Date(n).toISOString();

const leadNames = {
  "claude-code": "Claude Code",
  codex: "Codex",
  "google-gemini": "Gemini API",
  deepseek: "DeepSeek API",
} satisfies Record<BillingProvider, string>;

function LocalReview({ state, target, first, onChange }: {
  state: Ready;
  target: PeriodRequest;
  first: RefObject<HTMLInputElement | null>;
  onChange: (state: Ready) => void;
}) {
  const t = useT();
  const { approved, offer, progress } = state;
  const { terms, comparison, receipt } = offer;
  return <div data-testid="fleet-local-period-offer" className="space-y-2 tabular-nums">
    <div role="status" className="space-y-1">
      <p>{t("orchestration.localPeriodTerms", {
        from: utc(terms.expectedResetAtMs), until: utc(terms.resetAtMs), limit: usd(terms.limitNano),
      })}</p>
      <p>{t("orchestration.localPeriodCount", {
        accounts: receipt.accounts, turns: receipt.turns, reports: receipt.reports, held: receipt.held,
      })}</p>
      {"trigger" in target && comparison.occurrences !== null && <p>
        {t(target.trigger.kind === "cron" ? "orchestration.periodCronCoverage" : "orchestration.periodWebhookCoverage", {
          id: target.trigger.id, occurrences: comparison.occurrences, turns: receipt.turns,
        })}
      </p>}
      <p>{t("orchestration.batchExpires", { time: utc(Math.min(terms.resetAtMs, progress.expiresAtMs)) })}</p>
    </div>
    <p className="text-[var(--taomni-text-muted)]">{t(offer.logins ? "orchestration.fundedLoginSeparate" : offer.projects ? "orchestration.accountProjectsSeparate"
      : offer.runs ? "orchestration.accountRunsSeparate" : receipt.accountScope
      ? "orchestration.accountPeriodSeparate" : "orchestration.localPeriodSeparate")}</p>
    {offer.accounts.map((account, index) => {
      const money = (value: string) => account.currency + " " + usd(value);
      const history = comparison.windows.filter((row) => row.accountAlias === account.accountAlias);
      return <fieldset key={account.review} className="min-w-0 space-y-1 border-t border-[var(--taomni-card-border)] py-2">
        <legend className="font-medium">{t("orchestration.periodSourcesIdentity", {
          provider: account.provider, issuer: account.issuerAlias, account: account.accountAlias,
        })}</legend>
        <ol className="space-y-2" aria-label={t("orchestration.localPeriodReports", { account: account.accountAlias })}>
          {account.reports.map((report, i) => {
            const row = history.find((v) => v.startMs === report.startMs);
            return <li key={report.startMs} className="space-y-1">
              <p>{t("orchestration.windowsDates", {
                plan: account.planId, version: report.revision, start: utc(report.startMs), end: utc(report.endMs),
              })}</p>
              <p>{t("orchestration.windowsSigned", {
                time: utc(report.observedAtMs), used: money(report.usedNano), left: money(report.remainingNano),
              })}</p>
              {row && <p>{t("orchestration.localPeriodBilled", {
                count: row.turns, net: money(row.netNano), covered: money(row.throughReportNano), held: row.held,
              })}</p>}
              {i === account.reports.length - 1 && <p>{t("orchestration.localPeriodCurrent")}</p>}
            </li>;
          })}
        </ol>
        <label className="flex min-h-6 items-start gap-2">
          <input ref={index === 0 ? first : undefined} type="checkbox" className="taomni-checkbox"
            data-testid={`fleet-local-period-account-${index + 1}`} checked={approved.includes(account.review)}
            onChange={(e) => onChange({ ...state, approved: e.target.checked ? [...approved, account.review]
              : approved.filter((id) => id !== account.review) })} />
          {t("orchestration.localPeriodAgree", { account: account.accountAlias, limit: usd(terms.limitNano), until: utc(terms.resetAtMs) })}
        </label>
      </fieldset>;
    })}
    {offer.cycleReviews && <FleetSharedCycles periods={offer.cycleReviews} currency={offer.accounts[0].currency} receipt={receipt}
      approved={approved} includeSharedCycles={state.includeSharedCycles}
      onChange={(selected, includeSharedCycles) => onChange({ ...state, approved: selected, includeSharedCycles })} />}
    {offer.logins && <FleetLoginRotations cycles={offer.cycleReviews} logins={offer.logins} currency={offer.accounts[0].currency}
      reports={offer.accounts[0].reports}
      approved={approved} allRotations={state.allRotations}
      onChange={(selected, allRotations) => onChange({ ...state, approved: selected, allRotations })} />}
    {offer.projects && <fieldset data-testid="fleet-account-projects" className="min-w-0 space-y-2">
      <legend className="font-medium">{t("orchestration.accountProjectsCount", { count: offer.projects.length })}</legend>
      {offer.projects.map((row, index) => <label key={row.review} className="flex min-h-6 items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" checked={approved.includes(row.review)}
          data-testid={`fleet-account-project-${index + 1}`}
          onChange={(e) => onChange({ ...state, approved: e.target.checked ? [...approved, row.review]
            : approved.filter((id) => id !== row.review) })} />
        <span className="min-w-0 break-words">
          {t("orchestration.accountProjectTerms", { project: row.projectAlias, runs: row.runs, turns: row.turns,
            net: offer.accounts[0].currency + " " + usd(row.netNano),
            covered: offer.accounts[0].currency + " " + usd(row.coveredNano) })}
        </span>
      </label>)}
      <label className="flex min-h-6 items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" checked={state.allProjects} data-testid="fleet-account-projects-consent"
          onChange={(e) => onChange({ ...state, allProjects: e.target.checked })} />
        {t("orchestration.accountProjectsConsent")}
      </label>
    </fieldset>}
    {offer.runs && <fieldset data-testid="fleet-account-runs" className="min-w-0 space-y-2">
      <legend className="font-medium">{t("orchestration.accountRunsCount", { count: offer.runs.length })}</legend>
      {offer.runs.map((row, index) => <label key={row.review} className="flex min-h-6 items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" checked={approved.includes(row.review)}
          data-testid={`fleet-account-run-${index + 1}`}
          onChange={(e) => onChange({ ...state, approved: e.target.checked ? [...approved, row.review]
            : approved.filter((id) => id !== row.review) })} />
        <span className="min-w-0 break-words">
          {t(row.state === "active" ? "orchestration.accountRunActive" : "orchestration.accountRunSettled", { run: row.runId })}
          {row.projectAlias && row.leadAgent && <>{" · "}{t("orchestration.accountProjectLead", {
            project: row.projectAlias, lead: leadNames[row.leadAgent],
          })}</>}
          {" · "}{t("orchestration.accountRunTerms", { count: row.turns,
            net: offer.accounts[0].currency + " " + usd(row.netNano),
            covered: offer.accounts[0].currency + " " + usd(row.coveredNano) })}
        </span>
      </label>)}
      <label className="flex min-h-6 items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" checked={state.allRuns} data-testid="fleet-account-runs-consent"
          onChange={(e) => onChange({ ...state, allRuns: e.target.checked })} />
        {t("orchestration.accountRunsConsent", { limit: usd(terms.limitNano), until: utc(terms.resetAtMs) })}
      </label>
    </fieldset>}
    {terms.carryReview && <label className="flex min-h-6 items-start gap-2">
      <input type="checkbox" className="taomni-checkbox" checked={state.carry} data-testid="fleet-local-period-carry"
        onChange={(e) => onChange({ ...state, carry: e.target.checked })} />
      {t("orchestration.localPeriodHold", { held: receipt.held })}
    </label>}
  </div>;
}

// Local terms remain editable. Any edit revokes the old ticket, and the
// form stays in this mode until the owner checks again or dismisses it.
export function usePeriodRollover({
  target, generation, epoch, budget, limitNano, resetAtMs, disabled, onStart, onChange,
}: Props) {
  const t = useT();
  const trigger = !!target && "trigger" in target;
  const provider = target && "runId" in target && budget?.resetAtMs
    ? accountProvider(target.scopeKey, target.runId, budget.resetAtMs) : undefined;
  const shared = target && "runId" in target && budget?.resetAtMs
    ? allRunsProvider(target.scopeKey, target.runId, budget.resetAtMs) : undefined;
  const main = fleet((s) => enabled(s, generation, trigger, !!(provider || shared), !!shared));
  const checkLabel = t(shared ? "orchestration.accountRunsCheck" : provider ? "orchestration.accountPeriodCheck" : "orchestration.localPeriodCheck");
  const unlocked = vault((s) => s.securityEpoch === epoch && !s.requiresUnlock && !s.transitionPending && s.state !== "locked");
  const permitted = main && unlocked && !!target && !!budget && !budget.previousPeriodUnresolved
    && (!!budget.carryReview || (!budget.actorRecoveryRequired && budget.reservedNano === "0" && budget.unknownNano === "0"));
  const anchor = shared && target && "runId" in target ? target.runId : undefined;
  const access = fleet((s) => projectAccess(s, anchor));
  const projects = vault((s) => s.state === "unlocked") && access;
  const support = fleet((s) => s.capabilities.includes("billing.accountProjectRotations"));
  const rotations = !!projects && support;
  const cycleSupport = fleet((s) => s.capabilities.includes("billing.accountSharedCycles"));
  const cycles = rotations && cycleSupport;
  const idleSupport = fleet((s) => s.capabilities.includes("billing.accountIdleWindows"));
  const idleAvailable = rotations && idleSupport;
  const [includeIdle, setIncludeIdle] = useState(false);
  const profile = permitted ? JSON.stringify([target, generation, epoch, projects, rotations, cycles, idleAvailable]) : "";
  const terms: LocalTerms = { expectedResetAtMs: budget?.resetAtMs ?? 0, resetAtMs, limitNano,
    ...(budget?.carryReview ? { carryReview: budget.carryReview } : {}) };
  const termKey = JSON.stringify(terms);
  const [state, setState] = useState<State>();
  const [scope, setScope] = useState<"runs" | "projects" | "rotations" | "cycles">("runs");
  const broad = scope !== "runs";
  const split = scope === "cycles";
  const rotated = split || scope === "rotations";
  const idle = rotated && idleAvailable && includeIdle;
  const sequence = useRef(0);
  const loading = useRef(false);
  const reviewing = useRef<PeriodAuthority | undefined>(undefined);
  const awaitingReceipt = useRef<PeriodAuthority | undefined>(undefined);
  useLayoutEffect(() => () => { awaitingReceipt.current?.dispose(); }, []);
  const ticket = useRef<string | null>(null);
  const read = useRef<HTMLButtonElement>(null);
  const readProjects = useRef<HTMLButtonElement>(null);
  const readRotations = useRef<HTMLButtonElement>(null);
  const readCycles = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const first = useRef<HTMLInputElement>(null);
  const restore = useRef(false);
  const reviewFocus = useRef<Element | null>(null);
  const progress = state && "progress" in state ? state.progress : undefined;
  const expired = useDeadline(progress && Number.isFinite(resetAtMs) ? Math.min(progress.expiresAtMs, resetAtMs) : undefined);
  const busy = !expired && (state?.phase === "checking" || state?.phase === "paused");
  const ready = !expired && state?.phase === "ready" ? state : undefined;
  const active = !!profile && !!state;
  const resetConsent = useEffectEvent(onChange);

  function release() {
    sequence.current++;
    reviewing.current?.dispose();
    reviewing.current = undefined;
    loading.current = false;
    reviewFocus.current = null;
    const id = ticket.current;
    ticket.current = null;
    if (id) void cancelPeriod(generation, id).catch(() => {});
  }

  useLayoutEffect(() => {
    setState(undefined);
    setScope("runs");
    setIncludeIdle(false);
    resetConsent();
    return release;
  }, [budget, generation, profile]);

  useLayoutEffect(() => {
    setState((previous) => previous ? { phase: "stale" } : undefined);
    resetConsent();
    return release;
  }, [termKey]);

  useLayoutEffect(() => {
    if (expired) {
      release();
      resetConsent();
    }
    const opener = split && readCycles.current ? readCycles.current : rotated && readRotations.current ? readRotations.current
      : broad && readProjects.current ? readProjects.current : read.current;
    if (!active && restore.current) {
      restore.current = false;
      opener?.focus({ preventScroll: true });
    }
    const next = busy ? cancel.current : ready ? first.current : opener;
    if (active && next?.isConnected) {
      const current = next.ownerDocument.activeElement;
      // Some WebViews leave focus on the initiating field, others blur a
      // disabled button. Never move it back from a newer editing target.
      if (current === next.ownerDocument.body || current === reviewFocus.current) {
        next.focus({ preventScroll: true });
        reviewFocus.current = busy ? next : null;
      } else {
        reviewFocus.current = null;
      }
    }
  }, [active, busy, expired, ready, broad, rotated, split]);

  function dismiss() {
    release();
    onChange();
    restore.current = true;
    setState(undefined);
  }

  async function check(previous?: PeriodProgress, mode: typeof scope = "runs") {
    const acrossProjects = mode !== "runs";
    const sharedPeriods = mode === "cycles";
    const changes = sharedPeriods || mode === "rotations";
    const reviewIdle = changes && includeIdle;
    if (reviewIdle && !idleAvailable) return;
    if (!target || !permitted || disabled || loading.current || !validLocalTerms(terms)) return;
    if ((acrossProjects && !projects) || (changes && !rotations) || (sharedPeriods && !cycles)) return;
    if (previous && (scope !== mode || state?.phase !== "paused" || expired || ticket.current !== previous.ticket)) return;
    if (!previous) {
      release();
      onStart();
    }
    const key = ++sequence.current;
    const permittedNow = () => {
      const secure = vault.getState();
      const owner = fleet.getState();
      return (!sharedPeriods || owner.capabilities.includes("billing.accountSharedCycles"))
        && (!reviewIdle || owner.capabilities.includes("billing.accountIdleWindows"))
        && (!changes || owner.capabilities.includes("billing.accountProjectRotations"))
        && (!acrossProjects
        || (secure.state === "unlocked" && projects === projectAccess(owner, anchor))) && secure.securityEpoch === epoch && !secure.requiresUnlock
        && !secure.transitionPending && secure.state !== "locked" && enabled(owner, generation, trigger, !!(provider || shared), !!shared);
    };
    if (!previous) {
      reviewing.current = observePeriodAuthority(permittedNow, () => {
        release();
        onChange();
        setIncludeIdle(false);
        setState({ phase: "stale" });
      });
    }
    const authority = reviewing.current;
    if (!authority || !authority.current()) return;
    const live = () => key === sequence.current && authority.current();
    loading.current = true;
    setScope(mode);
    reviewFocus.current = (sharedPeriods ? readCycles : changes ? readRotations : acrossProjects ? readProjects : read).current?.ownerDocument.activeElement ?? null;
    onChange();
    let cursor = previous;
    setState({ phase: "checking", progress: previous });
    try {
      for (;;) {
        const reply = await inspectRollover(generation, target, terms, cursor, !!shared, acrossProjects, changes, sharedPeriods, reviewIdle);
        if (!live()) {
          if (!cursor && reply.status === "scanning") void cancelPeriod(generation, reply.progress.ticket).catch(() => {});
          return;
        }
        if (!("progress" in reply)) {
          authority.dispose();
          reviewing.current = undefined;
          ticket.current = null;
          setState(reply.status === "absent" ? { phase: "absent" } : { phase: "limit", turns: reply.turns });
          return;
        }
        ticket.current = reply.progress.ticket;
        if (reply.status === "ready") {
          setState({ phase: "ready", authority, progress: reply.progress, offer: reply.offer, approved: [], carry: false, allRuns: false, allProjects: false, allRotations: false, includeSharedCycles: false });
          return;
        }
        if (!cursor && reply.progress.turns > 128) {
          setState({ phase: "paused", progress: reply.progress });
          return;
        }
        cursor = reply.progress;
        setState({ phase: "checking", progress: cursor });
      }
    } catch {
      if (live()) {
        release();
        setState({ phase: "failed" });
      }
    } finally {
      if (sequence.current === key) loading.current = false;
    }
  }

  const decision = permitted && target && ready && !disabled && (!broad || projects) && broad === !!ready.offer.projects
    && (!split || cycles) && split === !!ready.offer.cycleReviews
    && (!rotated || rotations) && rotated === !!ready.offer.logins
    ? localDecision(ready.offer, target, ready.progress, ready.approved, ready.carry,
      ready.allRuns, ready.allProjects, ready.allRotations, ready.includeSharedCycles, idle) : undefined;

  const control = permitted && target ? <div className="space-y-2 break-words" onKeyDown={(event) => {
    if (!active || event.key !== "Escape" || event.repeat || event.nativeEvent.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    event.stopPropagation();
    dismiss();
  }}>
    {shared && "runId" in target
      ? <p className="text-[var(--taomni-text-muted)]" data-testid="fleet-account-runs-scope">
        {t("orchestration.accountRunsHint", { provider: shared, run: target.runId })}</p>
      : provider && "runId" in target
      ? <p className="text-[var(--taomni-text-muted)]" data-testid="fleet-account-period-scope">
        {t("orchestration.accountPeriodHint", { provider, run: target.runId })}</p>
      : <p className="text-[var(--taomni-text-muted)]">{t("orchestration.localPeriodHint")}</p>}
    {projects && <p className="text-[var(--taomni-text-muted)]" data-testid="fleet-account-projects-scope">
      {t("orchestration.accountProjectsHint")}
    </p>}
    {rotations && <p className="text-[var(--taomni-text-muted)]" data-testid="fleet-account-login-scope">
      {t("orchestration.fundedLoginHint")}
    </p>}
    {cycles && <p className="text-[var(--taomni-text-muted)]" data-testid="fleet-account-cycle-scope">
      {t("orchestration.sharedCyclesHint")}
    </p>}
    {idleAvailable && <label className="flex min-h-6 items-start gap-2">
      <input data-testid="fleet-login-include-idle" type="checkbox" className="taomni-checkbox"
        checked={includeIdle} disabled={disabled || busy} onChange={(event) => {
          release();
          setState(undefined);
          onChange();
          setIncludeIdle(event.target.checked);
        }} />
      <span>{t("orchestration.loginIdleOption")}</span>
    </label>}
    <div className="flex flex-wrap gap-2">
      <Button data-testid="fleet-local-period-check" ref={read} disabled={disabled || busy || !validLocalTerms(terms)}
        busy={!broad && busy && state?.phase === "checking"} onClick={() => void check()}>
        {projects ? t("orchestration.accountRunsNarrowCheck") : checkLabel}
      </Button>
      {projects && <Button data-testid="fleet-project-period-check" ref={readProjects}
        disabled={disabled || busy || !validLocalTerms(terms)} busy={broad && !rotated && busy && state?.phase === "checking"}
        onClick={() => void check(undefined, "projects")}>{t("orchestration.accountProjectsCheck")}</Button>}
      {rotations && <Button data-testid="fleet-login-period-check" ref={readRotations}
        disabled={disabled || busy || !validLocalTerms(terms)} busy={rotated && !split && busy && state?.phase === "checking"}
        onClick={() => void check(undefined, "rotations")}>{t("orchestration.fundedLoginCheck")}</Button>}
      {cycles && <Button data-testid="fleet-shared-cycle-check" ref={readCycles}
        disabled={disabled || busy || !validLocalTerms(terms)} busy={split && busy && state?.phase === "checking"}
        onClick={() => void check(undefined, "cycles")}>{t("orchestration.sharedCyclesCheck")}</Button>}
      {active && <Button data-testid="fleet-local-period-dismiss" ref={cancel} onClick={dismiss}>
        {t(busy ? "orchestration.periodScanStop" : "orchestration.localPeriodDismiss")}
      </Button>}
      {!expired && state?.phase === "paused" && <Button data-testid="fleet-local-period-continue" onClick={() => void check(progress, scope)}>
        {t("orchestration.periodScanStart")}
      </Button>}
    </div>
    {busy && progress && <p role="progressbar" aria-live="polite" data-testid="fleet-local-period-progress"
      aria-label={split ? t("orchestration.sharedCyclesCheck") : rotated ? t("orchestration.fundedLoginCheck") : broad ? t("orchestration.accountProjectsCheck") : checkLabel} aria-valuenow={progress.checked} aria-valuemin={0} aria-valuemax={progress.turns}>
      {t("orchestration.periodScanProgress", { checked: progress.checked.toLocaleString(getLocale()),
        turns: progress.turns.toLocaleString(getLocale()), limit: PERIOD_LIMIT.toLocaleString(getLocale()) })}
    </p>}
    {(expired || state?.phase === "failed" || state?.phase === "absent") && <p role="alert" data-testid="fleet-local-period-error">
      {t(split ? "orchestration.sharedCyclesError" : rotated ? "orchestration.fundedLoginError" : broad ? "orchestration.accountProjectsError" : shared ? "orchestration.accountRunsError" : provider ? "orchestration.accountPeriodError" : "orchestration.localPeriodError")}
    </p>}
    {state?.phase === "limit" && <p role="alert">{t("orchestration.windowsLimit", { turns: state.turns, limit: PERIOD_LIMIT })}</p>}
    {state?.phase === "stale" && <p role="status" data-testid="fleet-local-period-stale">{t("orchestration.localPeriodChanged")}</p>}
    {ready && <LocalReview state={ready} target={target} first={first} onChange={(next) => {
      if (reviewing.current !== ready.authority || !ready.authority.current()) return;
      onChange();
      setState(next);
    }} />}
  </div> : null;

  // The form clears its terms immediately on submission. Transfer only
  // the original live approval, then observe it until budget.set settles.
  function submitted() {
    if (!decision || !ready || reviewing.current !== ready.authority
      || ticket.current !== ready.progress.ticket || awaitingReceipt.current
      || Math.min(ready.progress.expiresAtMs, ready.offer.terms.resetAtMs) <= Date.now()
      || !ready.authority.submit()) return false;
    awaitingReceipt.current = ready.authority;
    reviewing.current = undefined;
    ticket.current = null;
    return true;
  }

  function receiptAllowed() {
    return !decision || (!!ready && awaitingReceipt.current === ready.authority && ready.authority.current());
  }

  function finished() {
    if (!ready || awaitingReceipt.current !== ready.authority) return;
    ready.authority.dispose();
    awaitingReceipt.current = undefined;
  }

  return { control, active, busy, expired: active && expired, pending: active && !decision, receiptAllowed,
    decision, receipt: decision ? ready?.offer.receipt : undefined, submitted, finished };
}
