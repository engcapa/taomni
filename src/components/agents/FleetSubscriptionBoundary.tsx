import { useEffectEvent, useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useT } from "../../lib/i18n";
import { billingCurrency, billingIdentifier } from "../../lib/orchestration/billingTerms";
import { validNano } from "../../lib/orchestration/nanoUsd";
import { fields } from "../../lib/orchestration/workerOperation";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";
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
type Boundary = {
  coverage?: Coverage;
  provider: string;
  previousStartMs: number;
  startMs: number;
  endMs: number;
  review: string;
} & (Source | { accounts: Member[] });
type Target = { scopeKey: string; renewalReview: string } & ({ runId: string } | { trigger: Trigger });
type Result = Target & { status: "boundary" | "triggerBoundary"; boundary: Boundary | null };
type Props = { runId: string; trigger?: Trigger; generation: string; epoch: number; budget?: Budget; onChange: () => void };
type Choice = { key: string; state: "busy" | "failed" | "absent" }
  | { key: string; state: "ready"; boundary: Boundary; selected: boolean };

const revision = (raw: unknown) => validNano(raw) && raw !== "0" && BigInt(raw) <= 9223372036854775807n;

function validSource(item: Source) {
  return billingIdentifier(item.planId)
    && typeof item.accountAlias === "string" && /^[a-f0-9]{16}$/.test(item.accountAlias)
    && revision(item.previousRevision) && revision(item.revision);
}

function validAccounts(accounts: Member[]) {
  if (!Array.isArray(accounts) || accounts.length < 2 || accounts.length > 8) return false;
  let previous = "";
  let turns = 0;
  for (const member of accounts) {
    if (!fields(member, 6) || !validSource(member) || member.accountAlias <= previous
      || !billingCurrency(member.currency) || !Number.isSafeInteger(member.turns) || member.turns < 1) return false;
    previous = member.accountAlias;
    turns += member.turns;
  }
  return turns <= 128;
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

function validCoverage(value: Boundary, independent: boolean) {
  if (!independent) return !("coverage" in value);
  const counts = value.coverage;
  return !!counts && fields(counts, 2) && Number.isSafeInteger(counts.occurrences) && Number.isSafeInteger(counts.turns)
    && counts.occurrences > 0 && counts.occurrences <= counts.turns && counts.turns <= 128
    && (!("accounts" in value) || value.accounts.reduce((sum, member) => sum + member.turns, 0) === counts.turns);
}

function valid(value: Boundary, budget: Budget, provider: string, shared: boolean, independent: boolean) {
  if (!value || typeof value !== "object") return false;
  const last = budget.closedPeriods?.[0];
  const sources = "accounts" in value
    ? shared && fields(value, independent ? 7 : 6) && validAccounts(value.accounts)
    : fields(value, independent ? 10 : 9) && validSource(value);
  return sources && validCoverage(value, independent) && (value.provider === "claude-code" || value.provider === "codex")
    && (provider === "invoices" || value.provider === provider)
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

export function useSubscriptionBoundary({ runId, trigger, generation, epoch, budget, onChange }: Props) {
  const t = useT();
  const enabled = fleet((s) => s.connected && s.windowLabel === "main" && s.capabilities.includes("billing.boundary"));
  const independent = fleet((s) => s.capabilities.includes("billing.triggerBoundary"));
  const direct = independent ? trigger : undefined;
  const groups = fleet((s) => s.capabilities.includes("billing.sharedBoundary"));
  const invoices = fleet((s) => s.capabilities.includes("billing.turnBoundary"));
  const [choice, setChoice] = useState<Choice>();
  const current = useRef(0);
  const scopeKey = budget?.scopeKey;
  const renewalReview = budget?.renewalReview;
  const scope = scopeKey?.match(/^acct:([a-zA-Z0-9._:-]{1,128})\|src:(claude-code|codex)\|env:local\|run:([^|]+)\|reset:[^|]+$/);
  const byTurn = invoices && (direct ? validTrigger(direct, scopeKey)
    : billingIdentifier(runId) && (scopeKey === "run:" + runId || scopeKey === "trigger:cron-" + runId));
  const shared = byTurn && groups;
  const provider = byTurn ? "invoices" : scope && (scope[3] === runId || scope[3] === "*") ? scope[2] : undefined;
  const key = enabled && generation && scopeKey && renewalReview && provider
    ? JSON.stringify([generation, epoch, runId, scopeKey, renewalReview, budget?.resetAtMs, shared, direct]) : "";
  const item = key && choice?.key === key ? choice : undefined;
  const offer = item?.state === "ready" ? item.boundary : undefined;
  const selected = item?.state === "ready" && item.selected;
  const expired = useDeadline(offer?.endMs);
  const busy = item?.state === "busy";
  const clearConsent = useEffectEvent(onChange);

  useLayoutEffect(() => {
    current.current++;
    // Losing the offer can reveal a different, previously entered date.
    clearConsent();
    setChoice(undefined);
    return () => { current.current++; };
  }, [key, budget]);

  async function check() {
    if (!key || !budget || !provider || !scopeKey || !renewalReview || busy) return;
    const ticket = ++current.current;
    onChange();
    setChoice({ key, state: "busy" });
    const live = () => {
      const secret = vault.getState();
      const owner = fleet.getState();
      return ticket === current.current && epoch === secret.securityEpoch && !secret.requiresUnlock
        && !secret.transitionPending && secret.state !== "locked" && owner.connected && generation === owner.generation
        && owner.windowLabel === "main" && owner.capabilities.includes("billing.boundary")
        && (!trigger || independent === owner.capabilities.includes("billing.triggerBoundary"))
        && (!byTurn || (owner.capabilities.includes("billing.turnBoundary")
          && groups === owner.capabilities.includes("billing.sharedBoundary")));
    };
    try {
      const target = direct ? { trigger: direct, scopeKey, renewalReview } : { runId, scopeKey, renewalReview };
      const boundary = await read(generation, target, budget, provider, shared);
      if (!live()) return;
      setChoice(boundary ? { key, state: "ready", boundary, selected: false } : { key, state: "absent" });
    } catch {
      if (live()) setChoice({ key, state: "failed" });
    }
  }

  const control = key ? <div className="space-y-2">
    {byTurn && <p data-testid="fleet-period-turns" className="text-[var(--taomni-text-muted)]">
      {t(shared ? "orchestration.periodSharedProof" : "orchestration.periodTurnProof")}
    </p>}
    <Button data-testid="fleet-period-lookup" busy={busy} onClick={() => void check()}>
      {t("orchestration.periodLookup")}
    </Button>
    {item?.state === "absent" && <p role="status" data-testid="fleet-period-none">
      {t(direct ? "orchestration.periodTriggerAbsent" : shared ? "orchestration.periodSharedAbsent" : "orchestration.periodAbsent")}
    </p>}
    {(expired || item?.state === "failed") && <p role="alert" data-testid="fleet-period-error">{t("orchestration.periodFailed")}</p>}
    {offer && !expired && <>
      <div role="status" className="space-y-1 break-words" data-testid="fleet-period-offer">
        {direct && offer.coverage && <p data-testid="fleet-period-trigger">
          {t(direct.kind === "cron" ? "orchestration.periodCronCoverage" : "orchestration.periodWebhookCoverage", {
            id: direct.id, occurrences: offer.coverage.occurrences, turns: offer.coverage.turns,
          })}
        </p>}
        {"accounts" in offer ? <>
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
      <label className="flex min-h-6 items-center gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="fleet-period-select" checked={selected}
          onChange={(e) => {
            onChange();
            setChoice({ key, state: "ready", boundary: offer, selected: e.target.checked });
          }} />
        {t("accounts" in offer ? "orchestration.periodSharedSelect" : "orchestration.periodSelect")}
      </label>
    </>}
  </div> : null;
  return {
    control, busy, selected, expired: selected && expired,
    end: selected ? offer?.endMs : undefined,
    decision: selected && offer && !expired ? {
      ...(direct ? { trigger: direct, coverage: offer.coverage } : { runId }),
      review: offer.review, confirmed: true,
      ...("accounts" in offer ? { accounts: offer.accounts } : {}),
    } : undefined,
  };
}
