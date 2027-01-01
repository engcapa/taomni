import { billingProvider } from "../../lib/orchestration/billingProvider";
import { useEffectEvent, useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getLocale, useT } from "../../lib/i18n";
import { billingCurrency, billingIdentifier } from "../../lib/orchestration/billingTerms";
import { cancelPeriod, PERIOD_LIMIT, scanPeriod, type PeriodProgress } from "../../lib/orchestration/periodScan";
import { accountProvider, allRunsProvider, matchesRollover } from "../../lib/orchestration/periodRollover";
import { validNano } from "../../lib/orchestration/nanoUsd";
import { fields } from "../../lib/orchestration/workerOperation";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";
import { observePeriodAuthority, type PeriodAuthority } from "./periodAuthority";
import { usePeriodRollover } from "./FleetPeriodRollover";
import { FleetPeriodWindows } from "./FleetPeriodWindows";
import { FleetPeriodSources, sourceConsents, validSources, type SourceBoundary } from "./FleetPeriodSources";
import type { Budget } from "./budgetPeriod";

type Source = {
  accountAlias: string;
  planId: string;
  previousRevision: string;
  revision: string;
};
type Member = Source & { currency: string; turns: number };
type Trigger = { id: string; kind: string; projectId: string };
type Coverage = { occurrences: number; turns: number };
type Boundary = SourceBoundary | ({
  coverage?: Coverage;
  provider: string;
  previousStartMs: number;
  startMs: number;
  endMs: number;
  review: string;
} & (Source | { accounts: Member[] }));
type Target = { scopeKey: string; renewalReview: string } & ({ runId: string } | { trigger: Trigger });
type Result = Target & { status: "boundary" | "triggerBoundary"; boundary: Boundary | null };
type Props = { runId: string; trigger?: Trigger; generation: string; epoch: number; budget?: Budget;
  limitNano: string; manualEnd: number; onChange: () => void };
type Choice = { separate?: boolean } & ({ key: string; state: "failed" | "absent" | "cancelled" }
  | { key: string; state: "busy"; progress?: PeriodProgress }
  | { key: string; state: "paused"; progress: PeriodProgress }
  | { key: string; state: "limit"; turns: number }
  | { key: string; state: "ready"; authority: PeriodAuthority; boundary: Boundary; selected: boolean; reviews?: string[]; progress?: PeriodProgress });

const revision = (raw: unknown) => validNano(raw) && raw !== "0" && BigInt(raw) <= 9223372036854775807n;

function validSource(item: Source) {
  return billingIdentifier(item.planId)
    && typeof item.accountAlias === "string" && /^[a-f0-9]{16}$/.test(item.accountAlias)
    && revision(item.previousRevision) && revision(item.revision);
}

function validAccounts(accounts: Member[], expected?: number) {
  if (!Array.isArray(accounts) || accounts.length < 2 || accounts.length > 8) return false;
  let previous = "";
  let turns = 0;
  for (const member of accounts) {
    if (!fields(member, 6) || !validSource(member) || member.accountAlias <= previous
      || !billingCurrency(member.currency) || !Number.isSafeInteger(member.turns) || member.turns < 1) return false;
    previous = member.accountAlias;
    turns += member.turns;
  }
  return expected === undefined ? turns <= 128 : turns === expected;
}

function validTrigger(trigger: Trigger, scopeKey?: string) {
  return fields(trigger, 3) && typeof trigger.id === "string" && /^[a-zA-Z0-9_-]{1,128}$/.test(trigger.id)
    && (trigger.kind === "cron" || trigger.kind === "webhook") && typeof trigger.projectId === "string"
    && trigger.projectId.trim().length > 0 && scopeKey === "trigger:" + trigger.id;
}

function sameTarget(result: Result, target: Target) {
  if ("trigger" in target) {
    return result.status === "triggerBoundary" && "trigger" in result && validTrigger(result.trigger, target.scopeKey)
      && result.trigger.id === target.trigger.id && result.trigger.kind === target.trigger.kind
      && result.trigger.projectId === target.trigger.projectId;
  }
  return result.status === "boundary" && "runId" in result && result.runId === target.runId;
}

function validCoverage(value: Boundary, independent: boolean, total?: number) {
  if (!independent) return !("coverage" in value);
  const counts = value.coverage;
  return !!counts && fields(counts, 2) && Number.isSafeInteger(counts.occurrences) && Number.isSafeInteger(counts.turns)
    && counts.occurrences > 0 && counts.occurrences <= counts.turns && (total === undefined ? counts.turns <= 128 : counts.turns === total)
    && (!("accounts" in value) || value.accounts.reduce((sum, member) => sum + member.turns, 0) === counts.turns);
}

function valid(value: Boundary, budget: Budget, provider: string, shared: boolean,
  independent: boolean, total?: number, separate = false) {
  if (!value || typeof value !== "object") return false;
  const last = budget.closedPeriods?.[0];
  if ("sources" in value) {
    if (!separate || !shared || total === undefined || !validSources(value, independent, total)) return false;
  } else {
    if (separate || !billingProvider(value.provider)
      || (provider !== "invoices" && value.provider !== provider)) return false;
    const sources = "accounts" in value
      ? shared && fields(value, independent ? 7 : 6) && validAccounts(value.accounts, total)
      : fields(value, independent ? 10 : 9) && validSource(value);
    if (!sources) return false;
  }
  return validCoverage(value, independent, total)
    && typeof value.review === "string" && /^[a-f0-9]{64}$/.test(value.review)
    && [value.previousStartMs, value.startMs, value.endMs].every(Number.isSafeInteger)
    && value.previousStartMs >= 0 && value.previousStartMs < value.startMs
    && value.startMs === budget.resetAtMs && value.startMs <= Date.now()
    && (!last || (last.previousResetAtMs === value.previousStartMs && last.nextResetAtMs === value.startMs))
    && value.endMs > Date.now() && value.endMs <= 8.64e15;
}

async function read(generation: string, target: Target, budget: Budget, provider: string, shared: boolean) {
  const raw = await invoke<{ generation: string; result: Result }>("orchestration_subscription_balance", {
    request: { generation, action: {
      type: "trigger" in target ? "triggerBoundary" : "boundary",
      ...target, ...(shared ? { includeAccounts: true } : {}),
    } },
  });
  if (!fields(raw, 2) || raw.generation !== generation || !fields(raw.result, 5)) throw new Error();
  const result = raw.result;
  if (!sameTarget(result, target) || result.scopeKey !== target.scopeKey
    || result.renewalReview !== target.renewalReview
    || (result.boundary !== null && !valid(result.boundary, budget, provider, shared, "trigger" in target))) throw new Error();
  return result.boundary;
}

export function useSubscriptionBoundary({ runId, trigger, generation, epoch, budget, limitNano, manualEnd, onChange }: Props) {
  const t = useT();
  const enabled = fleet((s) => s.connected && s.windowLabel === "main" && s.capabilities.includes("billing.boundary"));
  const independent = fleet((s) => s.capabilities.includes("billing.triggerBoundary"));
  const direct = independent ? trigger : undefined;
  const separateCapability = fleet((s) => s.capabilities.includes("billing.sourceBoundary"));
  const scans = fleet((s) => s.capabilities.includes("billing.periodScan"));
  const groups = fleet((s) => s.capabilities.includes("billing.sharedBoundary"));
  const invoices = fleet((s) => s.capabilities.includes("billing.turnBoundary"));
  const [choice, setChoice] = useState<Choice>();
  const current = useRef(0);
  const outstanding = useRef<string | null>(null);
  const reading = useRef<PeriodAuthority | undefined>(undefined);
  const writing = useRef<PeriodAuthority | undefined>(undefined);
  useLayoutEffect(() => () => { writing.current?.dispose(); }, []);
  const lookup = useRef<HTMLButtonElement>(null);
  const sourceLookup = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const select = useRef<HTMLInputElement>(null);
  const scopeKey = budget?.scopeKey;
  const renewalReview = budget?.renewalReview;
  const scope = scopeKey?.match(/^acct:([a-zA-Z0-9._:-]{1,128})\|src:(claude-code|codex|google-gemini|deepseek)\|env:local\|run:([^|]+)\|reset:[^|]+$/);
  const byTurn = invoices && (direct ? validTrigger(direct, scopeKey)
    : billingIdentifier(runId) && (scopeKey === "run:" + runId || scopeKey === "trigger:cron-" + runId));
  const shared = byTurn && groups;
  const paged = scans && shared && (!!direct || scopeKey === "run:" + runId);
  const sourcesEnabled = separateCapability && paged;
  const accountScope = !direct && !!scopeKey && !!budget?.resetAtMs
    && !!(accountProvider(scopeKey, runId, budget.resetAtMs) ?? allRunsProvider(scopeKey, runId, budget.resetAtMs));
  const provider = byTurn ? "invoices" : scope && (scope[3] === runId || scope[3] === "*") ? scope[2] : undefined;
  const key = enabled && generation && scopeKey && renewalReview && provider
    ? JSON.stringify([generation, epoch, runId, scopeKey, renewalReview, budget?.resetAtMs, shared, direct, paged, sourcesEnabled]) : "";
  const item = key && choice?.key === key ? choice : undefined;
  const offer = item?.state === "ready" ? item.boundary : undefined;
  const selected = item?.state === "ready" && item.selected;
  const sourceOffer = offer && "sources" in offer ? offer : undefined;
  const pending = !!sourceOffer && !selected;
  const progress = item && "progress" in item ? item.progress : undefined;
  const expired = useDeadline(progress ? Math.min(offer?.endMs ?? Infinity, progress.expiresAtMs) : offer?.endMs);
  const busy = !expired && (item?.state === "busy" || item?.state === "paused");
  const clearConsent = useEffectEvent(onChange);

  function release() {
    reading.current?.dispose();
    reading.current = undefined;
    const ticket = outstanding.current;
    outstanding.current = null;
    if (ticket) void cancelPeriod(generation, ticket).catch(() => {});
  }

  useLayoutEffect(() => {
    current.current++;
    // Losing the offer can reveal a different, previously entered date.
    clearConsent();
    setChoice(undefined);
    return () => { current.current++; release(); };
  }, [key, budget, generation]);

  useLayoutEffect(() => {
    if (!paged || (!progress && item?.state !== "cancelled")) return;
    const restore = item?.separate ? sourceLookup : lookup;
    const node = busy ? cancel.current : !expired && offer ? select.current : restore.current;
    if (node?.isConnected && node.ownerDocument.activeElement === node.ownerDocument.body) node.focus({ preventScroll: true });
  }, [paged, busy, expired, progress, item?.state, item?.separate, offer]);

  const local = usePeriodRollover({
    generation, epoch, budget, limitNano, resetAtMs: selected || pending ? NaN : manualEnd, disabled: busy || selected || pending,
    target: key && (paged || accountScope) && scopeKey && renewalReview
      ? { ...(direct ? { trigger: direct } : { runId }), scopeKey, renewalReview } : undefined,
    onChange,
    onStart: () => {
      current.current++;
      release();
      setChoice(undefined);
    },
  });

  function stop() {
    current.current++;
    release();
    onChange();
    setChoice({ key, state: "cancelled", separate: item?.separate });
  }

  async function check(resume?: PeriodProgress, separate = false) {
    if (local.active || (separate && !sourcesEnabled)) return;
    if (!key || !budget || !provider || !scopeKey || !renewalReview || (busy && !resume)) return;
    if (resume && (expired || item?.state !== "paused" || outstanding.current !== resume.ticket)) return;
    if (!resume) release();
    const ticket = ++current.current;
    const permitted = () => {
      const secret = vault.getState();
      const owner = fleet.getState();
      return epoch === secret.securityEpoch && !secret.requiresUnlock
        && !secret.transitionPending && secret.state !== "locked" && owner.connected && generation === owner.generation
        && owner.windowLabel === "main" && owner.capabilities.includes("billing.boundary")
        && (!trigger || independent === owner.capabilities.includes("billing.triggerBoundary"))
        && (!paged || owner.capabilities.includes("billing.periodScan"))
        && (!separate || owner.capabilities.includes("billing.sourceBoundary"))
        && (!byTurn || (owner.capabilities.includes("billing.turnBoundary")
          && groups === owner.capabilities.includes("billing.sharedBoundary")));
    };
    if (!resume) {
      reading.current = observePeriodAuthority(permitted, () => {
        current.current++;
        release();
        onChange();
        setChoice({ key, state: "cancelled", separate });
      });
    }
    const authority = reading.current;
    if (!authority?.current()) return;
    const live = () => ticket === current.current && authority.current();
    onChange();
    setChoice({ key, state: "busy", progress: resume, separate });
    try {
      const target = direct ? { trigger: direct, scopeKey, renewalReview } : { runId, scopeKey, renewalReview };
      if (paged) {
        let cursor = resume;
        for (;;) {
          const result = await scanPeriod<Boundary>(generation, target, cursor, separate);
          if (!live()) {
            if (!cursor && "progress" in result) void cancelPeriod(generation, result.progress.ticket).catch(() => {});
            return;
          }
          if (result.status === "standard") break;
          if (!("progress" in result)) {
            outstanding.current = null;
            release();
            setChoice(result.status === "limit" ? { key, state: "limit", turns: result.turns, separate } : { key, state: "absent", separate });
            return;
          }
          outstanding.current = result.progress.ticket;
          if (result.status === "ready") {
            if (!valid(result.boundary, budget, provider, shared, !!direct, result.progress.turns, separate)) throw new Error();
            setChoice({ key, state: "ready", authority, boundary: structuredClone(result.boundary), selected: false, progress: result.progress, separate });
            return;
          }
          if (!cursor && result.progress.turns > 128) {
            setChoice({ key, state: "paused", progress: result.progress, separate });
            return;
          }
          cursor = result.progress;
          setChoice({ key, state: "busy", progress: cursor, separate });
        }
      }
      if (separate) throw new Error();
      const boundary = await read(generation, target, budget, provider, shared);
      if (!live()) return;
      if (!boundary) release();
      setChoice(boundary ? { key, state: "ready", authority, boundary: structuredClone(boundary), selected: false }
        : { key, state: "absent" });
    } catch {
      if (live()) {
        release();
        setChoice({ key, state: "failed", separate });
      }
    }
  }

  const control = key ? <div className="space-y-2" onKeyDown={(event) => {
    if (event.key !== "Escape" || event.repeat || event.nativeEvent.isComposing || event.keyCode === 229
      || !item?.separate || (!progress && !sourceOffer)) return;
    event.preventDefault();
    event.stopPropagation();
    stop();
  }}>
    {byTurn && <p data-testid="fleet-period-turns" className="text-[var(--taomni-text-muted)]">
      {t(shared ? "orchestration.periodSharedProof" : "orchestration.periodTurnProof")}
    </p>}
    <Button ref={lookup} data-testid="fleet-period-lookup" busy={!item?.separate && busy && item?.state === "busy"} disabled={busy || local.active} onClick={() => void check()}>
      {t("orchestration.periodLookup")}
    </Button>
    {sourcesEnabled && <div className="space-y-1">
      <p className="text-[var(--taomni-text-muted)]">{t("orchestration.periodSourcesProof")}</p>
      <Button ref={sourceLookup} data-testid="fleet-period-source-lookup" disabled={busy || local.active}
        busy={!!item?.separate && busy && item?.state === "busy"} onClick={() => void check(undefined, true)}>
        {t("orchestration.periodSourcesLookup")}
      </Button>
    </div>}
    {progress && !expired && <p role="progressbar" aria-live="polite" data-testid="fleet-period-progress"
      aria-label={t("orchestration.periodScanStart")} aria-valuemin={0}
      aria-valuenow={progress.checked} aria-valuemax={progress.turns}>
      {t("orchestration.periodScanProgress", { checked: progress.checked.toLocaleString(getLocale()),
        turns: progress.turns.toLocaleString(getLocale()), limit: PERIOD_LIMIT.toLocaleString(getLocale()) })}
    </p>}
    {busy && progress && <div className="flex flex-wrap gap-2">
      <Button ref={cancel} data-testid="fleet-period-stop" onClick={stop}>{t("orchestration.periodScanStop")}</Button>
      {item?.state === "paused" && <Button data-testid="fleet-period-continue"
        onClick={() => void check(item.progress, item.separate)}>{t("orchestration.periodScanStart")}</Button>}
    </div>}
    {item?.state === "limit" && <p role="alert" data-testid="fleet-period-limit">
      {t("orchestration.periodScanLimit", { turns: item.turns.toLocaleString(getLocale()), limit: PERIOD_LIMIT.toLocaleString(getLocale()) })}
    </p>}
    {item?.state === "cancelled" && <p role="status" data-testid="fleet-period-stopped">{t("orchestration.periodScanStopped")}</p>}
    {item?.state === "absent" && <p role="status" data-testid="fleet-period-none">
      {t(item.separate ? "orchestration.periodSourcesAbsent" : paged ? "orchestration.periodScanAbsent" : direct ? "orchestration.periodTriggerAbsent"
        : shared ? "orchestration.periodSharedAbsent" : "orchestration.periodAbsent")}
    </p>}
    {(expired || item?.state === "failed") && <p role="alert" data-testid="fleet-period-error">{t("orchestration.periodFailed")}</p>}
    {offer && !expired && <>
      <div role="status" className="space-y-1 break-words" data-testid="fleet-period-offer">
        {progress && <p>{t("orchestration.batchExpires", { time: new Date(Math.min(progress.expiresAtMs, offer.endMs)).toISOString() })}</p>}
        {direct && offer.coverage && <p data-testid="fleet-period-trigger">
          {t(direct.kind === "cron" ? "orchestration.periodCronCoverage" : "orchestration.periodWebhookCoverage", {
            id: direct.id, occurrences: offer.coverage.occurrences, turns: offer.coverage.turns,
          })}
        </p>}
        {"sources" in offer ? null : "accounts" in offer ? <>
          <p>{offer.provider} · {t("orchestration.periodSharedDates", { start: new Date(offer.startMs).toISOString(),
            end: new Date(offer.endMs).toISOString() })}</p>
          <p>{t("orchestration.periodSharedPrior", { start: new Date(offer.previousStartMs).toISOString(),
            end: new Date(offer.startMs).toISOString() })}</p>
          <ol className="space-y-1" data-testid="fleet-period-accounts">
            {offer.accounts.map((account) => <li key={account.accountAlias}>
              {account.accountAlias} · {account.planId} · {account.currency} · {t("orchestration.periodSharedReports", {
                turns: account.turns, previous: account.previousRevision, current: account.revision,
              })}
            </li>)}
          </ol>
        </> : <>
          <p>{offer.provider} · {offer.accountAlias} · {offer.planId}</p>
          <p>{t("orchestration.periodPrior", { revision: offer.previousRevision, start: new Date(offer.previousStartMs).toISOString(),
            end: new Date(offer.startMs).toISOString() })}</p>
          <p>{t("orchestration.periodNext", { revision: offer.revision, start: new Date(offer.startMs).toISOString(),
            end: new Date(offer.endMs).toISOString() })}</p>
        </>}
      </div>
      {"sources" in offer ? <FleetPeriodSources offer={offer} first={select}
        reviews={item?.state === "ready" ? item.reviews ?? [] : []}
        onChange={(reviews) => {
          if (item?.state !== "ready" || !item.authority.current()) return;
          onChange();
          const all = offer.sources.every((row) => reviews.includes(row.review));
          setChoice({ ...item, selected: all, reviews });
        }} /> : <label className="flex min-h-6 items-center gap-2">
        <input ref={select} type="checkbox" className="taomni-checkbox" data-testid="fleet-period-select" checked={selected}
          onChange={(e) => {
            if (item?.state !== "ready" || !item.authority.current()) return;
            onChange();
            setChoice({ ...item, selected: e.target.checked });
          }} />
        {t("accounts" in offer ? "orchestration.periodSharedSelect" : "orchestration.periodSelect")}
      </label>}
    </>}
    {sourceOffer && <Button data-testid="fleet-period-source-dismiss" onClick={stop}>
      {t("orchestration.periodSourcesDismiss")}
    </Button>}
    {shared && (!!direct || scopeKey === "run:" + runId) && budget?.resetAtMs && scopeKey && renewalReview
      && <FleetPeriodWindows key={key} generation={generation} epoch={epoch} budget={budget}
        target={{ ...(direct ? { trigger: direct } : { runId }), scopeKey, renewalReview, resetAtMs: budget.resetAtMs }} />}
  </div> : null;
  const approval = item?.state === "ready" && item.selected ? item.authority : undefined;
  function submitted() {
    if (local.decision) return local.submitted();
    if (!approval || approval !== reading.current || !offer || writing.current
      || outstanding.current !== (progress?.ticket ?? null)
      || Math.min(offer.endMs, progress?.expiresAtMs ?? Infinity) <= Date.now() || !approval.submit()) return false;
    writing.current = approval;
    reading.current = undefined;
    outstanding.current = null;
    return true;
  }

  function finished() {
    local.finished();
    if (!approval || writing.current !== approval) return;
    approval.dispose();
    writing.current = undefined;
  }

  return {
    control, selected, pending, localPending: local.pending, localControl: local.control,
    busy: busy || local.busy, expired: ((selected || pending) && expired) || local.expired,
    end: selected ? offer?.endMs : undefined,
    submitted, finished,
    acknowledged: (receipt: Budget) => (!approval || (writing.current === approval && approval.current()))
      && local.receiptAllowed() && matchesRollover(receipt.subscriptionRollover, local.receipt)
      && receipt.subscriptionBoundaryReview === (local.decision?.review ?? (selected && !expired ? offer?.review : undefined)),
    decision: local.decision ?? (selected && offer && !expired ? {
      ...(direct ? { trigger: direct, coverage: offer.coverage } : { runId }),
      review: offer.review, confirmed: true,
      ...(progress ? { batch: { ticket: progress.ticket, turns: progress.turns } } : {}),
      ...("accounts" in offer ? { accounts: offer.accounts } : {}),
      ...("sources" in offer ? { sourceConsents: sourceConsents(offer) } : {}),
    } : undefined),
  };
}
