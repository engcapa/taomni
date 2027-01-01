import { useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { pageDebits, type TurnFilter } from "../../lib/orchestration/accountPageDebits";
import { accountPriceWindows, type WindowFilter } from "../../lib/orchestration/accountPriceWindows";
import type { Catalog, Identity } from "../../lib/orchestration/providerAccounts";
import {
  createAccountOrigins, readAccountEvidence, type AccountPage, type AccountTurn, type ResponseEstimate,
} from "../../lib/orchestration/providerAccountEvidence";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { usd as decimal } from "./budgetPeriod";
import { FleetResponseWindows, signedDelta } from "./FleetResponseWindows";

const statusKeys = {
  reserved: "orchestration.evidenceReserved",
  unknown: "orchestration.evidenceUnknown",
  mixed: "orchestration.evidenceMixed",
  settled: "orchestration.evidenceSettled",
  released: "orchestration.evidenceReleased",
} as const;

function MessagesProfile({ usage }: { usage: NonNullable<AccountTurn["gatewayUsage"]> }) {
  const t = useT();
  if (!usage.messagesProfile) return null;
  const { standardTier, priorityTier, batchTier, standardSpeed, fastSpeed, thinkingReports } = usage.messagesProfile;
  return <div className="space-y-1" data-testid="fleet-login-message-profile">
    <p>{t("orchestration.messagesServiceTier", {
      standard: standardTier, priority: priorityTier, batch: batchTier,
      missing: usage.requests - standardTier - priorityTier - batchTier,
    })}</p>
    <p>{t("orchestration.messagesSpeed", {
      standard: standardSpeed, fast: fastSpeed, missing: usage.requests - standardSpeed - fastSpeed,
    })}</p>
    {usage.reasoning === null && <p>{t("orchestration.messagesThinkingMissing", {
      known: thinkingReports, requests: usage.requests,
    })}</p>}
  </div>;
}

function ResponsesService({ usage }: { usage: NonNullable<AccountTurn["gatewayUsage"]> }) {
  const t = useT();
  if (!usage.responsesService) return null;
  const { default: standard, flex, scale, priority, fast, ultrafast, auto } = usage.responsesService;
  const missing = usage.requests - standard - flex - scale - priority - fast - ultrafast - auto;
  return <div className="space-y-1" data-testid="fleet-login-response-service">
    <p>{t("orchestration.responsesService", { standard, flex, scale })}</p>
    <p>{t("orchestration.responsesSpeeds", { priority, fast, ultrafast })}</p>
    <p>{t("orchestration.responsesUnknown", { auto, missing })}</p>
  </div>;
}

function ResponseBudget({ turn, reference }: { turn: AccountTurn; reference: string }) {
  const t = useT();
  if (turn.settledNano === null) {
    return <p data-testid="fleet-login-response-budget">{t(turn.status === "released"
      ? "orchestration.responseReleased" : "orchestration.responseHeld")}</p>;
  }
  const difference = BigInt(turn.settledNano) - BigInt(reference);
  const amount = decimal((difference < 0n ? -difference : difference).toString());
  return <p data-testid="fleet-login-response-budget">
    {difference === 0n ? t("orchestration.responseEqual") : t(difference > 0n
      ? "orchestration.responseHigher" : "orchestration.responseLower", { amount })}
    {" "}{t("orchestration.responseBudgetNote")}
  </p>;
}

type TurnUsage = { turn: AccountTurn; usage: NonNullable<AccountTurn["gatewayUsage"]> };

function PriceWindows({ parts }: { parts: ResponseEstimate["referenceWindows"] }) {
  const t = useT();
  if (!parts) return null;
  return <div data-testid="fleet-login-response-windows">
    <p>{t("orchestration.responseWindows", { count: parts.length })}</p>
    <ol className="list-decimal ps-5">
      {parts.map((part, index) => (
        <li key={index}>
          {part.afterUnusedRefresh && <p data-testid="fleet-login-unused-refresh">
            {t("orchestration.responseUnusedRefresh")}
          </p>}
          {(part.afterIssuerChange || part.issuerChanges !== undefined) && <p data-testid="fleet-login-issuer-change">
            {part.issuerChanges && part.issuerChanges > 1
              ? t("orchestration.responseIssuerChanges", { count: part.issuerChanges })
              : t("orchestration.responseIssuerChange")}
          </p>}
          {t("orchestration.responseWindowPart", {
            count: part.requests, amount: decimal(part.referenceNanoUsd),
          })}
        </li>
      ))}
    </ol>
  </div>;
}

function ResponseComparison({ turn, usage }: TurnUsage) {
  const t = useT();
  const comparison = usage.responsesComparison;
  if (!comparison) return null;
  const { agree, different, partial, service } = comparison;
  const unmatched = usage.requests - agree - different - partial;
  return <div className="space-y-1" data-testid="fleet-login-response-comparison">
    <p>{t("orchestration.responsesCompared", { agree, different, partial, unmatched })}</p>
    {service && <p>{t("orchestration.responsesMatchingService", {
      standard: service.default, flex: service.flex, scale: service.scale, priority: service.priority,
      fast: service.fast, ultrafast: service.ultrafast, auto: service.auto,
    })}</p>}
    {agree === usage.requests && <p data-testid="fleet-login-response-reference">
      {comparison.referenceNanoUsd === undefined
        ? t("orchestration.responsePriceMissing")
        : t("orchestration.responsePrice", { amount: decimal(comparison.referenceNanoUsd) })}
    </p>}
    <PriceWindows parts={comparison.referenceWindows} />
    {comparison.referenceNanoUsd !== undefined && (
      turn.settledNano !== null && (turn.unassignedOnDispatch || turn.records !== agree)
        ? <p className="text-[var(--taomni-warning-text)]">{t("orchestration.responseDebitScope")}</p>
        : <ResponseBudget turn={turn} reference={comparison.referenceNanoUsd} />
    )}
    <p className={different ? "text-[var(--taomni-warning-text)]" : undefined}>
      {t(different ? "orchestration.responsesDisagree" : "orchestration.responsesComparisonLimit")}
    </p>
  </div>;
}

function GatewayCounts({ usage, turn }: TurnUsage) {
  const t = useT();
  const { requests, measured, inputTokens, outputTokens, cacheRead, cacheWrite, messagesCache, responsesCache, reasoning } = usage;
  return <div className="space-y-1 border-l-2 border-[var(--taomni-card-border)] pl-2">
    <p>{t("orchestration.gatewayCoverage", { measured, requests })}</p>
    <MessagesProfile usage={usage} />
    <ResponsesService usage={usage} />
    {usage.responsesEstimate && <div className="space-y-1" data-testid="fleet-login-response-estimate">
      <p>{t("orchestration.responseEstimate", { amount: decimal(usage.responsesEstimate.referenceNanoUsd) })}</p>
      <PriceWindows parts={usage.responsesEstimate.referenceWindows} />
      <p className="text-ui-warning">{t("orchestration.responseEstimateHold")}</p>
    </div>}
    <ResponseComparison usage={usage} turn={turn} />
    {inputTokens === null || outputTokens === null
      ? <p className="text-[var(--taomni-warning-text)]">{t("orchestration.gatewayMissing")}</p>
      : <>
        <p>{t("orchestration.gatewayTotal", { input: inputTokens, output: outputTokens })}</p>
        {cacheRead !== null && <p>{t("orchestration.gatewayRead", { count: cacheRead })}</p>}
        {cacheWrite !== null && <div data-testid="fleet-login-message-cache" className="space-y-1">
          <p>{t("orchestration.gatewayWrite", { count: cacheWrite })}</p>
          <p>{messagesCache
            ? t("orchestration.messagesLifetime", { short: messagesCache.ttl5mTokens, long: messagesCache.ttl1hTokens })
            : t("orchestration.messagesLifetimeMissing")}</p>
        </div>}
        {responsesCache && <div className="space-y-1" data-testid="fleet-login-response-cache">
          <p>{t("orchestration.gatewayWrite", { count: responsesCache.tokens })}</p>
          <p>{responsesCache.ttl30mTokens === null || responsesCache.ttl12hTokens === null
            ? t("orchestration.responsesLifetimeMissing")
            : t("orchestration.responsesLifetime", { short: responsesCache.ttl30mTokens, long: responsesCache.ttl12hTokens })}</p>
        </div>}
        {reasoning !== null && <p>{t("orchestration.gatewayReasoning", { count: reasoning })}</p>}
      </>}
  </div>;
}

function Row({ turn, position, numbered }: { turn: AccountTurn; position: number; numbered: boolean }) {
  const t = useT();
  const bill = turn.invoice;
  const title = t("orchestration.evidenceTurn", {
    ref: turn.turnRef.slice(0, 16), instance: turn.instanceAlias, version: turn.credentialGeneration,
  });
  return <li value={position} className="space-y-1 break-words border-t border-[var(--taomni-card-border)] pt-2 tabular-nums">
    <p className="break-all font-medium">{numbered ? t("orchestration.pageWindowTitle", { position, title }) : title}</p>
    {!turn.sameCredential && <p>{t("orchestration.evidenceEarlier")}</p>}
    <p>{t("orchestration.evidenceScopes", {
      status: t(statusKeys[turn.status]), scopes: turn.scopes, held: turn.heldScopes,
    })}</p>
    {turn.maxHoldNano !== null && <p>{t("orchestration.evidenceHold", { amount: decimal(turn.maxHoldNano) })}</p>}
    {turn.settledNano !== null && <p>{t("orchestration.evidenceDebit", { amount: decimal(turn.settledNano) })}</p>}
    <p>{turn.bound ? turn.records ? t("orchestration.evidenceMetered", { count: turn.records })
      : t("orchestration.evidenceUnmetered") : t("orchestration.evidenceUnbound")}</p>
    {turn.gatewayUsage && <GatewayCounts usage={turn.gatewayUsage} turn={turn} />}
    {turn.unassignedOnDispatch && <p className="text-[var(--taomni-warning-text)]">{t("orchestration.evidenceUnassigned")}</p>}
    <p>{bill ? t("orchestration.evidenceBill", {
      version: bill.revision, at: new Date(bill.meteredAtMs).toISOString(),
      total: bill.currency + " " + decimal(bill.totalNano), usd: decimal(bill.budgetNano),
    }) : t("orchestration.evidenceNoBill")}</p>
  </li>;
}

const filterLabels = {
  all: "orchestration.pageAllTurns",
  statement: "orchestration.pageStatement",
  compared: "orchestration.pageCompared",
  variance: "orchestration.pageVariance",
  local: "orchestration.pageLocal",
  pending: "orchestration.pagePending",
  mixed: "orchestration.pageMixed",
  released: "orchestration.pageReleased",
  unlogged: "orchestration.pageUnlogged",
  previous: "orchestration.pagePrevious",
} as const;

type Totals = NonNullable<ReturnType<typeof pageDebits>>;

function ResponseSummary({ summary }: { summary: Totals }) {
  const t = useT();
  const { counts, estimate, comparison } = summary;
  return <>
    {estimate && <p>{t("orchestration.pageProvisional", {
      count: counts.unlogged, requests: estimate.requests, amount: decimal(estimate.reference),
    })}</p>}
    {comparison && <>
      <p>{t("orchestration.pagePriced", {
        count: counts.compared, total: counts.statement, requests: comparison.requests,
      })}</p>
      <p>{t("orchestration.pageComparedAmounts", {
        reference: decimal(comparison.reference), debit: decimal(comparison.debit),
      })}</p>
      <p>{t("orchestration.pageNetDifference", {
        difference: signedDelta(comparison.debit, comparison.reference),
      })}</p>
      <p>{t("orchestration.pageDifferences", {
        above: comparison.above, below: comparison.below, equal: counts.compared - counts.variance,
      })}</p>
    </>}
  </>;
}

function Settled({ summary, scoped = false }: { summary: Totals; scoped?: boolean }) {
  const t = useT();
  const { counts, statement, local } = summary;
  return <>
    {statement !== null && <p>{t("orchestration.pageStatementSum", {
      count: counts.statement, amount: decimal(statement),
    })}</p>}
    {local !== null && <p>{t("orchestration.pageLocalSum", {
      count: counts.local, amount: decimal(local),
    })}</p>}
    {statement === null && local === null && <p>{t(scoped
      ? "orchestration.pageOriginEmpty" : "orchestration.pageNoDebit")}</p>}
  </>;
}

function PageLedger({ page }: { page: AccountPage }) {
  const t = useT();
  const [filter, setFilter] = useState<TurnFilter>("all");
  const [source, setSource] = useState("all");
  const [windowFilter, setWindowFilter] = useState<WindowFilter>("all");
  const summary = pageDebits(page.items);
  if (!summary) return <p role="alert">{t("orchestration.evidenceError")}</p>;
  const { counts, origins } = summary;
  const origin = origins.find(({ id }) => id === source);
  const subtotal = origin && pageDebits(origin.items);
  if (source !== "all" && !subtotal) return <p role="alert">{t("orchestration.evidenceError")}</p>;
  const selection = accountPriceWindows(summary, filter, origin, windowFilter);
  if (!selection) return <p role="alert">{t("orchestration.evidenceError")}</p>;
  const { visible } = selection;
  const describe = (entry: Totals["origins"][number]) => t("orchestration.pageOriginName", {
    instance: entry.instanceAlias, version: entry.credentialGeneration,
  });
  const options = (Object.keys(filterLabels) as TurnFilter[]).filter((key) => counts[key] > 0);
  return <>
    <div data-testid="fleet-login-page-debits" className="space-y-1 break-words tabular-nums">
      <p>{t("orchestration.pageDebits")}</p>
      <Settled summary={summary} />
      <p className="text-[var(--taomni-text-muted)]">{t("orchestration.pageExcluded", {
        held: counts.pending, mixed: counts.mixed, released: counts.released,
      })}</p>
    </div>
    {(summary.estimate || summary.comparison) && <div data-testid="fleet-login-response-summary"
      className="space-y-1 break-words tabular-nums">
      <p className="font-medium">{t("orchestration.pageResponses")}</p>
      <ResponseSummary summary={summary} />
      {summary.comparison && <p className="text-[var(--taomni-text-muted)]">{t("orchestration.pageComparedNote")}</p>}
    </div>}
    {origins.length > 1 && <label className="block">
      <span>{t("orchestration.pageOrigin")}</span>
      <select data-testid="fleet-login-origin-filter" value={source} className="taomni-input w-full"
        onChange={(event) => {
          const value = event.target.value;
          if (value === "all" || origins.some(({ id }) => id === value)) setSource(value);
        }}>
        <option value="all">{t("orchestration.pageOriginAll")}</option>
        {origins.map((entry) => <option key={entry.id} value={entry.id}>{describe(entry)}</option>)}
      </select>
    </label>}
    {options.length > 2 && <label className="block">
      <span>{t(subtotal ? "orchestration.pageOriginFilter" : "orchestration.pageFilter")}</span>
      <select data-testid="fleet-login-page-filter" value={filter} className="taomni-input w-full"
        onChange={(event) => {
          const next = options.find((key) => key === event.target.value);
          if (next) setFilter(next);
        }}>
        {options.map((key) => <option key={key} value={key}>
          {t(filterLabels[key], { count: subtotal?.counts[key] ?? counts[key] })}
        </option>)}
      </select>
    </label>}
    <FleetResponseWindows selection={selection} choice={windowFilter} choose={setWindowFilter} offset={page.offset} />
    {origin && subtotal && <div data-testid="fleet-login-origin-summary"
      className="space-y-1 break-words border-l-2 border-[var(--taomni-card-border)] pl-2 tabular-nums">
      <p className="font-medium">{describe(origin)}</p>
      <p role="status">
        {t("orchestration.pageOriginTotals", { count: subtotal.counts.all, shown: visible.length })}
        {!visible.length && windowFilter === "all" && <span className="block">{t("orchestration.pageOriginNoMatch")}</span>}
      </p>
      <Settled summary={subtotal} scoped />
      <ResponseSummary summary={subtotal} />
    </div>}
    <ol className="space-y-2" data-testid="fleet-login-evidence-list" start={page.offset + 1}>
      {visible.map(({ turn, index }) => (
        <Row key={turn.turnRef} turn={turn} position={page.offset + index + 1} numbered={windowFilter !== "all"} />
      ))}
    </ol>
  </>;
}

type Props = { catalog: Catalog; current?: Identity; candidate?: Identity };
type View = { target: Identity; state: "loading" | "error" } | { target: Identity; state: "ready"; page: AccountPage; ticket: number };

export function FleetAccountEvidence(props: Props) {
  const [origins] = useState(() => createAccountOrigins(props.catalog));
  useLayoutEffect(() => () => origins.clear(), [origins]);
  // Choosing a candidate retires the view and its pending read, while
  // comparisons across slots stay local to this authorized inventory.
  return <EvidenceView key={props.candidate?.slotRef} {...props} origins={origins} />;
}

function EvidenceView({ catalog, current, candidate, origins }: Props & {
  origins: ReturnType<typeof createAccountOrigins>;
}) {
  const t = useT();
  const epoch = useVaultStore((s) => s.securityEpoch);
  const subscription = useOrchestrationStore((s) => s.subscriptionId);
  const unlocked = useVaultStore((s) => s.state === "unlocked");
  const [view, setView] = useState<View>();
  const serial = useRef(0);
  const pending = useRef(false);
  const ownerVersion = useRef(0);
  const [version, setVersion] = useState(0);
  const owner = useRef<HTMLButtonElement>(null);
  const other = useRef<HTMLButtonElement>(null);
  const close = useRef<HTMLButtonElement>(null);
  const restore = useRef<HTMLButtonElement | null>(null);
  const busy = view?.state === "loading";
  const page = view?.state === "ready" ? view.page : undefined;

  function available() {
    const user = useVaultStore.getState();
    const fleet = useOrchestrationStore.getState();
    return !document.hidden && fleet.settingsOpen && fleet.connected && fleet.generation === catalog.generation
      && !!subscription && fleet.subscriptionId === subscription && (user.state === "unlocked") === unlocked
      && fleet.windowLabel === "main" && fleet.capabilities.includes("provider.accounts")
      && fleet.capabilities.includes("provider.accountEvidence") && user.securityEpoch === epoch
      && !user.transitionPending && !user.requiresUnlock && user.state !== "locked";
  }

  // A brief withdrawal may not unmount this panel. Invalidate both the
  // in-flight request and handlers from the old render before accepting more.
  useLayoutEffect(() => {
    let granted = true;
    const check = () => {
      const next = available();
      if (granted && !next) {
        origins.clear();
        serial.current++;
        pending.current = false;
        restore.current = null;
        setVersion(++ownerVersion.current);
        setView(undefined);
      }
      granted = next;
    };
    const stopFleet = useOrchestrationStore.subscribe(check);
    const stopVault = useVaultStore.subscribe(check);
    document.addEventListener("visibilitychange", check);
    check();
    return () => {
      serial.current++;
      pending.current = false;
      stopFleet();
      stopVault();
      document.removeEventListener("visibilitychange", check);
    };
  }, [catalog.generation, epoch, subscription, unlocked, origins]);
  useLayoutEffect(() => {
    const next = view ? close.current : restore.current;
    if (next?.isConnected && next.ownerDocument.activeElement === next.ownerDocument.body) {
      next.focus({ preventScroll: true });
    }
  }, [view]);

  function dismiss() {
    pending.current = false;
    serial.current++;
    setView(undefined);
  }

  async function load(target: Identity, previous?: AccountPage) {
    if (busy || pending.current || version !== ownerVersion.current || !available()) return;
    pending.current = true;
    const ticket = ++serial.current;
    const live = () => ticket === serial.current && version === ownerVersion.current && available();
    restore.current = target === current ? owner.current : other.current;
    setView({ target, state: "loading" });
    try {
      const result = await readAccountEvidence(catalog, target, previous);
      if (!live()) return;
      if (!unlocked && result.items.some((item) => item.gatewayUsage?.responsesEstimate)) throw new Error();
      const commit = await origins.prepare(result);
      if (!live()) return;
      if (!commit?.()) throw new Error();
      setView({ target, state: "ready", page: result, ticket });
    } catch {
      if (live()) setView({ target, state: "error" });
    } finally {
      if (ticket === serial.current) pending.current = false;
    }
  }

  if (!current && !candidate) return null;
  return <section className="space-y-2" data-testid="fleet-login-evidence" onKeyDown={(event) => {
    if (event.key !== "Escape" || event.defaultPrevented || event.nativeEvent.isComposing
      || event.keyCode === 229 || !event.currentTarget.contains(document.activeElement)) return;
    // Do not pass a held or modified Escape to the surrounding Settings modal.
    if (event.repeat || event.altKey || event.metaKey || event.ctrlKey || event.shiftKey) {
      event.stopPropagation();
      return;
    }
    if (view) {
      event.preventDefault();
      event.stopPropagation();
      dismiss();
    }
  }}>
    <p className="text-[var(--taomni-text-muted)]">{t("orchestration.evidenceHelp")}</p>
    <div className="flex flex-wrap gap-2">
      {current && <Button ref={owner} data-testid="fleet-login-evidence-active" disabled={busy}
        busy={busy && view.target === current} onClick={() => void load(current)}>
        {t("orchestration.evidenceActive")}
      </Button>}
      {candidate && <Button ref={other} data-testid="fleet-login-evidence-target" disabled={busy}
        busy={busy && view.target === candidate} onClick={() => void load(candidate)}>
        {t("orchestration.evidenceCandidate")}
      </Button>}
      {view && <Button ref={close} data-testid="fleet-login-evidence-close" onClick={dismiss}>
        {t("orchestration.evidenceClose")}
      </Button>}
    </div>
    {view && <p className="break-all" data-testid="fleet-login-evidence-account">
      {t("orchestration.evidenceAccount", { provider: catalog.provider, alias: view.target.accountAlias })}
      <span className="block">{t(view.target.active
        ? "orchestration.evidenceActiveLogin" : "orchestration.evidenceSelectedLogin", {
        instance: view.target.instanceAlias, version: view.target.credentialGeneration,
      })}</span>
    </p>}
    {busy && <p role="status">{t("orchestration.evidenceLoading")}</p>}
    {view?.state === "error" && <p role="alert" data-testid="fleet-login-evidence-error">{t("orchestration.evidenceError")}</p>}
    {page && view && <>
      <p role="status" data-testid="fleet-login-evidence-count">{page.total ? t("orchestration.evidenceRange", {
        from: page.offset + 1, to: page.offset + page.items.length, total: page.total,
      }) : t("orchestration.evidenceNone")}</p>
      {page.items.some((row) => row.gatewayUsage) && <p data-testid="fleet-login-meter-note"
        className="text-[var(--taomni-text-muted)]">{t("orchestration.gatewayNote")}</p>}
      {page.total > 0 && view.state === "ready" && <PageLedger key={view.ticket} page={page} />}
      {page.next && <Button data-testid="fleet-login-evidence-next" onClick={() => void load(view.target, page)}>
        {t("orchestration.evidenceNext")}
      </Button>}
    </>}
  </section>;
}
