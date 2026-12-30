import { useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import type { IndependentAccount, IndependentTarget } from "../../lib/orchestration/independentPeriods";
import {
  cancelLimit, confirmLimit, participant, reviewLimit, type LimitOffer, type PersonalTarget,
} from "../../lib/orchestration/independentLimit";
import { nanoUsd } from "../../lib/orchestration/nanoUsd";
import type { PeriodProgress } from "../../lib/orchestration/periodScan";
import { Button } from "../ui/Button";
import { usd } from "./budgetPeriod";
import { useDeadline } from "./FleetApproval";

type Props = {
  generation: string; source: IndependentTarget; account: IndependentAccount; turns: number;
  live: () => boolean; close: () => void;
};
type State = { step: "input" | "failed" | "expired" | "sending" | "uncertain" }
  | { step: "checking" | "paused"; progress?: PeriodProgress }
  | { step: "review"; source: PersonalTarget; offer: LimitOffer }
  | { step: "applied"; offer: LimitOffer; id: string };

const time = (ms: number) => new Date(ms).toISOString();

export function localReset(text: string) {
  if (!/^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}$/.test(text)) return NaN;
  const parsed = new Date(text);
  if (!Number.isSafeInteger(parsed.getTime())) return NaN;
  const offset = parsed.getTimezoneOffset() * 60000;
  const wall = new Date(parsed.getTime() - offset).toISOString().slice(0, 16);
  // Do not normalize a nonexistent spring-forward minute or silently choose
  // one of two occurrences of a repeated wall time.
  if (wall !== text) return NaN;
  for (const delta of [-86400000, 86400000]) {
    const alternative = new Date(parsed.getTime() + delta).getTimezoneOffset() * 60000;
    if (alternative !== offset && new Date(parsed.getTime() + alternative - offset).getTimezoneOffset() * 60000 === alternative) return NaN;
  }
  return parsed.getTime();
}

export function FleetIndependentLimit({ generation, account, source, turns, live, close }: Props) {
  const t = useT();
  const who = participant(account);
  const lapsed = account.state === "expiredUnused";
  const [replace, setReplace] = useState(false);
  const replacing = lapsed && replace;
  const creating = account.state === "missing" || replacing;
  const [amount, setAmount] = useState("");
  const [date, setDate] = useState("");
  const [state, setState] = useState<State>({ step: "input" });
  const [confirmed, setConfirmed] = useState(false);
  const ticket = useRef<string | undefined>(undefined);
  const serial = useRef(0);
  const writing = useRef(false);
  const active = useRef(false);
  const dialog = useRef<AbortController | null>(null);
  const first = useRef<HTMLInputElement>(null);
  const opener = useRef<HTMLButtonElement>(null);
  const accept = useRef<HTMLInputElement>(null);
  const exit = useRef<HTMLButtonElement>(null);
  const result = useRef<HTMLParagraphElement>(null);
  const reset = localReset(date);
  const limitNano = nanoUsd(amount);
  const proposal = state.step === "review" ? state.offer : null;
  const deadline = proposal ? Math.min(proposal.expiresAtMs, proposal.validUntilMs,
    creating ? proposal.resetAtMs : Infinity) : who.endMs;
  const expired = useDeadline(deadline);
  const pending = state.step === "checking" || state.step === "sending";
  const invalid = creating && (!limitNano || !Number.isSafeInteger(reset) || reset <= Date.now() || reset > who.endMs);
  const final = state.step === "applied" || state.step === "uncertain";

  function current(id: number) {
    return active.current && serial.current === id && live();
  }

  function discard() {
    serial.current++;
    dialog.current?.abort();
    dialog.current = null;
    const previous = ticket.current;
    ticket.current = undefined;
    if (previous && !writing.current) void cancelLimit(generation, previous).catch(() => {});
  }

  function leave() {
    if (writing.current) return;
    discard();
    close();
  }

  useLayoutEffect(() => {
    active.current = true;
    const hide = () => { if (document.hidden && !writing.current) leave(); };
    document.addEventListener("visibilitychange", hide);
    return () => {
      document.removeEventListener("visibilitychange", hide);
      active.current = false;
      discard();
    };
  }, []);

  useLayoutEffect(() => {
    if (expired && !final && !writing.current && state.step !== "expired") {
      discard();
      setState({ step: "expired" });
      return;
    }
    const node = state.step === "input" ? first.current ?? opener.current
      : state.step === "review" ? accept.current : result.current ?? exit.current;
    node?.focus({ preventScroll: true });
  }, [state.step, expired, replacing]);

  useLayoutEffect(() => {
    if (!pending) return;
    const id = serial.current;
    const timeout = window.setTimeout(() => {
      if (!current(id)) return;
      const uncertain = writing.current;
      discard();
      writing.current = false;
      setState({ step: uncertain ? "uncertain" : "failed" });
    }, 60_000);
    return () => window.clearTimeout(timeout);
  }, [pending]);

  async function prepare(previous?: PeriodProgress) {
    if (writing.current || invalid || expired || !live() || document.hidden
      || (!previous && state.step !== "input") || (previous && state.step !== "paused")) return;
    const change = creating
      ? { type: replacing ? "replace" as const : "set" as const, limitNano, resetAtMs: reset }
      : { type: "withdraw" as const };
    const request: PersonalTarget = { ...source, participant: who, change, turns,
      ...(lapsed ? { history: account.reports } : {}) };
    const id = ++serial.current;
    setState({ step: "checking", progress: previous });
    try {
      let cursor = previous;
      for (;;) {
        const page = await reviewLimit(generation, request, cursor);
        if (!current(id)) {
          void cancelLimit(generation, page.progress.ticket).catch(() => {});
          return;
        }
        ticket.current = page.progress.ticket;
        if (page.offer) {
          setConfirmed(false);
          setState({ step: "review", source: request, offer: page.offer });
          return;
        }
        if (!cursor && page.progress.turns > 128) {
          setState({ step: "paused", progress: page.progress });
          return;
        }
        cursor = page.progress;
        setState({ step: "checking", progress: cursor });
      }
    } catch {
      if (current(id)) {
        discard();
        setState({ step: "failed" });
      }
    }
  }

  function decision(offer: LimitOffer) {
    const prior = offer.previous;
    const earlier = prior ? t("orchestration.directPrior", {
      old: usd(prior.limitNano), issued: time(prior.issuedAtMs), expired: time(prior.resetAtMs),
      revision: prior.revision, start: time(prior.startMs), end: time(prior.endMs),
    }) + "\n" : "";
    return earlier + t(replacing ? "orchestration.directReplaceSummary"
      : creating ? "orchestration.directSetSummary" : "orchestration.directWithdrawSummary", {
      account: who.accountAlias, provider: who.provider, issuer: who.issuerAlias, run: source.runId,
      amount: usd(offer.limitNano), time: time(offer.resetAtMs),
    });
  }

  const actionLabel = t(replacing ? "orchestration.directReplaceAction"
    : creating ? "orchestration.directSetAction" : "orchestration.directWithdrawAction");

  async function commit() {
    if (state.step !== "review" || dialog.current || writing.current || !confirmed || expired
      || !live() || document.hidden || ticket.current !== state.offer.ticket) return;
    const id = serial.current;
    const control = new AbortController();
    dialog.current = control;
    try {
      const approved = await confirmAppDialog({
        title: actionLabel, confirmLabel: actionLabel, danger: true, signal: control.signal,
        message: decision(state.offer) + "\n\n" + t("orchestration.directNoRenewal"),
      });
      if (!approved || !current(id) || control.signal.aborted || !accept.current?.checked
        || document.hidden || Date.now() >= deadline) return;
      writing.current = true;
      setState({ step: "sending" });
      const operation = await confirmLimit(generation, state.source, state.offer);
      if (current(id)) setState({ step: "applied", offer: state.offer, id: operation });
    } catch {
      if (current(id)) setState({ step: writing.current ? "uncertain" : "failed" });
    } finally {
      if (dialog.current === control) dialog.current = null;
      if (current(id) && writing.current) {
        writing.current = false;
        ticket.current = undefined;
      }
    }
  }

  const idle = state.step === "input";
  return <div className="space-y-2 break-words" data-testid="fleet-direct-editor" aria-busy={pending}
    onKeyDown={(e) => {
      if (e.key !== "Escape" || e.nativeEvent.isComposing || e.keyCode === 229 || e.repeat) return;
      e.preventDefault();
      e.stopPropagation();
      leave();
    }}>
    <p className="font-medium" data-testid="fleet-direct-account">{t("orchestration.periodSourcesIdentity", {
      account: who.accountAlias, provider: who.provider, issuer: who.issuerAlias,
    })}</p>
    <p data-testid="fleet-direct-source">{t("orchestration.directSource", {
      plan: who.planId, revision: who.revision, end: time(who.endMs),
    })}</p>
    <p data-testid="fleet-direct-restriction">{t("orchestration.directNoRenewal")}</p>
    {idle && <>
      {lapsed && <div className="space-y-1" data-testid="fleet-direct-lapsed">
        <p>{t(replacing ? "orchestration.directReplaceHint" : "orchestration.directRetireHint")}</p>
        <Button variant="ghost" data-testid="fleet-direct-switch" disabled={expired} onClick={() => {
          discard();
          setConfirmed(false);
          setAmount("");
          setDate("");
          setReplace(!replace);
        }}>{t(replacing ? "orchestration.directOnlyRetire" : "orchestration.directInsteadReplace")}</Button>
      </div>}
      {creating ? <div className="space-y-2">
        <label className="block">{t("orchestration.directAmount")}
          <input className="taomni-input w-full" inputMode="decimal" autoComplete="off" data-testid="fleet-direct-amount"
            ref={first} value={amount} onChange={(e) => setAmount(e.target.value)} aria-invalid={!!amount && !limitNano} />
        </label>
        <label className="block">{t("orchestration.directDate")}
          <input className="taomni-input w-full" type="datetime-local" data-testid="fleet-direct-date" value={date}
            onChange={(e) => setDate(e.target.value)} aria-invalid={!!date && !(reset > Date.now() && reset <= who.endMs)} />
        </label>
        {invalid && (amount || date) && <p role="status" data-testid="fleet-direct-invalid">{t("orchestration.directInvalid")}</p>}
      </div> : <p data-testid="fleet-direct-check-unused">{t("orchestration.directUnused")}</p>}
      <Button ref={opener} data-testid="fleet-direct-check" disabled={invalid || expired}
        onClick={() => void prepare()}>{t("orchestration.directCheck")}</Button>
    </>}
    {(state.step === "checking" || state.step === "paused") && state.progress && <p data-testid="fleet-direct-progress"
      role="progressbar" aria-valuenow={state.progress.checked} aria-valuemax={turns} aria-valuemin={0}>
      {t("orchestration.directProgress", { count: state.progress.checked, total: turns })}
    </p>}
    {state.step === "paused" && <Button data-testid="fleet-direct-resume"
      onClick={() => void prepare(state.progress)}>{t("orchestration.periodScanStart")}</Button>}
    {proposal && !expired && <>
      <p className="select-text whitespace-pre-wrap" data-testid="fleet-direct-terms">{decision(proposal)}</p>
      <label className="flex min-h-6 items-start gap-2">
        <input ref={accept} className="taomni-checkbox" type="checkbox" data-testid="fleet-direct-consent"
          checked={confirmed} onChange={(e) => setConfirmed(e.target.checked)} />
        {t(replacing ? "orchestration.directBoth" : "orchestration.directConsent")}
      </label>
      <Button data-testid="fleet-direct-apply" disabled={!confirmed} onClick={() => void commit()}>
        {actionLabel}
      </Button>
    </>}
    {state.step === "sending" && <p role="status" data-testid="fleet-direct-last-check">{t("orchestration.directChecking")}</p>}
    {(state.step === "failed" || state.step === "expired" || state.step === "uncertain") &&
      <p ref={result} role="alert" tabIndex={-1} data-testid="fleet-direct-error">
        {t(state.step === "uncertain" ? "orchestration.directUncertain" :
          state.step === "expired" ? "orchestration.directExpired" : "orchestration.directUnavailable")}
      </p>}
    {state.step === "applied" && <p ref={result} role="status" tabIndex={-1} data-testid="fleet-direct-done">
      {t(replacing ? "orchestration.directReplaceDone"
        : creating ? "orchestration.directSetDone" : "orchestration.directWithdrawDone", { id: state.id })}
    </p>}
    <Button ref={exit} data-testid="fleet-direct-return" variant="ghost" disabled={state.step === "sending"}
      onClick={leave}>{t("orchestration.directReturn")}</Button>
  </div>;
}
