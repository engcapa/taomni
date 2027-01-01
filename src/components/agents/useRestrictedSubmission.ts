import { useLayoutEffect, useRef, type RefObject } from "react";
import { useT } from "../../lib/i18n";
import {
  confirmRestricted, RestrictedRenewalDeclined, type Rebuild, type RestrictedReview,
} from "../../lib/orchestration/restrictedRenewal";
import { matchingRenewal, type Budget } from "./budgetPeriod";
import type { IndependentOwner } from "./useIndependentOwner";

export type SubmitRestricted = (source: Rebuild, offer: RestrictedReview) => boolean;
type Flight = { valid: () => boolean; timer: number };
type Outcome = { id: string; budget: Budget } | "declined" | "unknown";
type Options = {
  generation: string;
  owner: IndependentOwner | null;
  prior?: Budget;
  current: () => boolean;
  pending: { current: boolean };
  readLimit: RefObject<HTMLButtonElement | null>;
  setBusy: (busy: boolean) => void;
  clear: () => void;
  setBudget: (budget: Budget) => void;
  setError: (message: string) => void;
  setMessage: (message: string) => void;
};

async function receive(generation: string, source: Rebuild, offer: RestrictedReview, prior: Budget) {
  const result = await confirmRestricted<Budget>(generation, source, offer);
  const restricted = result.budget?.restrictedFunding;
  const count = offer.consents.filter(({ type }) => type !== "exclude" && type !== "leave"
    && type !== "unused" && type !== "inactive" && type !== "lapsed").length;
  const { resetAtMs, limitNano } = source.terms;
  if (!restricted || restricted.review !== offer.review || restricted.accounts !== count
    || !matchingRenewal(result.budget, source.scopeKey, prior, resetAtMs, limitNano)) throw new Error();
  return result;
}

// The comparison authorizes submission. Its timer must not discard a later
// receipt for an already submitted renewal. Keep this in the run tools owner.
export function useRestrictedSubmission({
  generation, owner, prior, current, pending, readLimit, setBusy, clear, setBudget, setError, setMessage,
}: Options): SubmitRestricted {
  const t = useT();
  const active = useRef<Flight | null>(null);
  const restore = useRef<Flight | null>(null);
  useLayoutEffect(() => () => {
    if (active.current) {
      window.clearTimeout(active.current.timer);
      active.current = null;
      pending.current = false;
    }
  }, [pending]);

  useLayoutEffect(() => {
    if (active.current && !active.current.valid()) setMessage("");
    if (!restore.current) return;
    if (restore.current.valid()) readLimit.current?.focus({ preventScroll: true });
    else {
      clear();
      setMessage("");
      setError("");
    }
    restore.current = null;
  });

  return (source, offer) => {
    if (!generation || !prior || !owner?.current() || !current() || active.current || pending.current
      || prior.scopeKey !== source.scopeKey || prior.renewalReview !== source.renewalReview
      || prior.resetAtMs !== source.resetAtMs) return false;
    const flight = { valid: () => owner.current() && current(), timer: 0 };
    const finish = (outcome: Outcome) => {
      if (active.current !== flight) return;
      active.current = null;
      window.clearTimeout(flight.timer);
      pending.current = false;
      setBusy(false);
      setMessage("");
      if (!flight.valid()) return;
      restore.current = flight;
      if (typeof outcome === "string") {
        setError(t(outcome === "declined" ? "orchestration.limitedDeclined" : "orchestration.limitedUncertain"));
      } else {
        setBudget(outcome.budget);
        setMessage(t("orchestration.limitedApplied", { id: outcome.id }));
      }
    };

    active.current = flight;
    pending.current = true;
    setBusy(true);
    clear();
    setError("");
    setMessage(t("orchestration.limitedSending"));
    flight.timer = window.setTimeout(() => finish("unknown"), 60_000);
    void receive(generation, source, offer, prior).then(finish, (error: unknown) =>
      finish(error instanceof RestrictedRenewalDeclined ? "declined" : "unknown"));
    return true;
  };
}
