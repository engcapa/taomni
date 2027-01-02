import { useLayoutEffect, useRef, useState } from "react";
import type { ArchiveTarget } from "../../lib/orchestration/artifactRetirement";
import { checkoutProbeStart } from "../../lib/orchestration/retainedCheckout";
import { listCheckouts, type Checkout, type Inventory } from "../../lib/orchestration/worktreeRecovery";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { useDeadline } from "./FleetApproval";
import {
  beginOfsReviewClock as beginDeltaClock, bindOfsReviewClock as bindDeltaClock,
  remainingOfsReview as remainingDeltaReview, type OfsReviewClock as DeltaReviewClock,
} from "./ofsReviewDeadline";

type Step = "open" | "next" | "inspect" | "compare" | "keep" | "back" | "cancel";
type Notice<R> = R | "changed" | "uncertain";
export interface CheckoutReviewProps extends ArchiveTarget {
  epoch: number;
  subscription: string;
  disabled: boolean;
  owned: () => boolean;
  begin: () => (() => void) | undefined;
}

interface Actions<I, M, R, P> {
  capability: "worktree.retained" | "worktree.retainedTree" | "worktree.retainedIndex" | "worktree.retainedIndexV3" | "worktree.retainedIndexV4"
    | "worktree.retainedConflicts" | "worktree.retainedPackedConflicts" | "worktree.retainedPackedOfsConflicts" | "worktree.retainedPackedRefConflicts" | "worktree.registration" | "worktree.unregistered";
  inspect: (target: ArchiveTarget, choice: Checkout) => Promise<I | P>;
  compare: (target: ArchiveTarget, view: I) => Promise<M | P>;
  keep?: (target: ArchiveTarget, view: I, proof: M) => Promise<R | P>;
  dismiss: (target: ArchiveTarget, review: string) => Promise<void>;
}

// The owner reviews use one exclusive backend approval slot. Keep
// their distinct capabilities and typed IPC validators outside this hook.
export function useCheckoutReview<
  I extends { review: string; worktreeId: string; expiresAtMs: number },
  M extends { review: string | null },
  R extends { recordedAtMs: number },
  P extends { reason: string },
>({ epoch, subscription, disabled, begin, owned, ...target }: CheckoutReviewProps, api: Actions<I, M, R, P>) {
  const [page, setPage] = useState<Inventory>();
  const [selected, setSelected] = useState("");
  const [busy, setBusy] = useState<Step>();
  const [notice, setNotice] = useState<Notice<R>>();
  const [inspection, setInspection] = useState<I>();
  const [measured, setMeasured] = useState<M>();
  const [protection, setProtection] = useState<P>();
  const [accepted, setAccepted] = useState(false);
  const opener = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const version = useRef(0);
  // The user can select another comparison method after opening the
  // inventory. Retain the exact IPC route that issued this approval.
  const ticket = useRef<(() => Promise<void>) | undefined>(undefined);
  const pending = useRef<Step | undefined>(undefined);
  const release = useRef<(() => void) | undefined>(undefined);
  const restore = useRef(false);
  // Both delta modes have independent original owner tickets, with the
  // same bounded renderer lifetime. Older loose/direct reviews are unchanged.
  const deltaReview = api.capability === "worktree.retainedPackedOfsConflicts"
    || api.capability === "worktree.retainedPackedRefConflicts";
  const conflictReview = api.capability === "worktree.retainedConflicts" || api.capability === "worktree.retainedPackedConflicts" || deltaReview;
  const deltaClock = useRef<DeltaReviewClock | undefined>(undefined);
  const [, tickDelta] = useState(0);
  const wallExpired = useDeadline(!deltaReview && (!measured || measured.review || conflictReview)
    ? inspection?.expiresAtMs : undefined);
  const remaining = deltaReview && inspection ? remainingDeltaReview(deltaClock.current, inspection.review) : null;
  const expired = wallExpired || remaining === 0;

  useLayoutEffect(() => {
    if (remaining === null || remaining === 0) return;
    const clock = deltaClock.current;
    const timer = window.setTimeout(() => {
      if (clock && deltaClock.current === clock) {
        clock.expired = true;
        tickDelta((n) => n + 1);
      }
    }, Math.max(1, Math.ceil(remaining)));
    return () => window.clearTimeout(timer);
  }, [inspection, remaining]);
  const choice = page?.items.find((row) => row.worktreeId === selected);
  const confirming = !!measured?.review;
  const prompt = !!inspection && (!measured || confirming);

  function current(request: number) {
    const state = fleet.getState();
    const auth = vault.getState();
    return owned() && request === version.current && state.connected && !state.loading && state.windowLabel === "main"
      && state.subscriptionId === subscription && state.generation === target.generation
      && state.capabilities.includes("worktree.recovery") && state.capabilities.includes(api.capability)
      && ((api.capability !== "worktree.unregistered" && api.capability !== "worktree.retainedTree")
        || state.capabilities.includes("worktree.retained"))
      && ((api.capability !== "worktree.retainedIndexV3" && api.capability !== "worktree.retainedIndexV4"
        && !conflictReview)
        || state.capabilities.includes("worktree.retainedIndex"))
      && ((api.capability !== "worktree.retainedIndex" && api.capability !== "worktree.retainedIndexV3"
        && api.capability !== "worktree.retainedIndexV4" && !conflictReview)
        || (state.capabilities.includes("worktree.retained") && state.capabilities.includes("worktree.retainedTree")))
      && state.runs.some((r) => r.id === target.runId && r.state === "archived")
      && !auth.transitionPending && !auth.requiresUnlock && auth.state === "unlocked" && auth.securityEpoch === epoch;
  }

  function revoke(review?: string | null) {
    if (review) void api.dismiss(target, review).catch(() => {});
  }

  function dismissTicket() {
    // A Vault transition may unmount us while the original dismissal is
    // pending. Take this exact route once, before yielding to the IPC.
    const dismiss = ticket.current;
    ticket.current = undefined;
    return dismiss?.();
  }

  function relinquish() {
    release.current?.();
    release.current = undefined;
  }

  useLayoutEffect(() => () => {
    ++version.current;
    void dismissTicket()?.catch(() => {});
    relinquish();
  }, [target.generation, target.runId, epoch, subscription]);

  useLayoutEffect(() => {
    if (busy) return;
    if (page) cancel.current?.focus({ preventScroll: true });
    else if (restore.current) {
      restore.current = false;
      opener.current?.focus();
    }
  }, [busy, page, inspection, measured, expired]);

  function reset() {
    deltaClock.current = undefined;
    ticket.current = undefined;
    setAccepted(false);
    setInspection(undefined);
    setMeasured(undefined);
    setProtection(undefined);
  }

  function close(message?: Notice<R>) {
    reset();
    relinquish();
    restore.current = true;
    setNotice(message);
    setPage(undefined);
    setSelected("");
  }

  function blocked(result: I | M | R | P): result is P {
    return "reason" in result;
  }

  function protect(result: P) {
    reset();
    setProtection(result);
  }

  async function act(step: Step) {
    const active = pending.current;
    if (!current(version.current) || (disabled && !page)) return;
    if (active && (step !== "cancel" || active === "cancel" || active === "back")) return;
    if (step === "keep" && !api.keep) return;
    if (step === "inspect" && (!choice || inspection)) return;
    if ((step === "compare" || step === "keep") && (!accepted || expired || !inspection
      || inspection.worktreeId !== selected || (step === "keep" ? !confirming : !!measured))) return;
    if (step === "compare" && deltaReview && inspection && remainingDeltaReview(deltaClock.current, inspection.review) === 0) {
      tickDelta((n) => n + 1);
      return;
    }
    if (step === "open") {
      if (page || release.current) return;
      release.current = begin();
      if (!release.current) return;
    }
    const request = ++version.current;
    pending.current = step;
    setBusy(step);
    setAccepted(false);
    setNotice(undefined);
    setProtection(undefined);
    try {
      if (step === "open" || step === "next") {
        const result = await listCheckouts(target, step === "next" ? page : undefined);
        if (!current(request)) return;
        reset();
        setSelected("");
        setPage(result);
      } else if (step === "inspect" && choice) {
        const clock = deltaReview ? beginDeltaClock() : undefined;
        const view = await api.inspect(target, choice);
        if (!current(request)) {
          if (!blocked(view)) revoke(view.review);
        } else if (blocked(view)) protect(view);
        else if (!page || page.archivedAtMs > checkoutProbeStart(view.expiresAtMs)
          || (clock && !bindDeltaClock(clock, view.review, view.expiresAtMs))) {
          revoke(view.review);
          close("changed");
        } else {
          deltaClock.current = clock;
          ticket.current = () => api.dismiss(target, view.review);
          setInspection(view);
        }
      } else if (step === "compare" && inspection) {
        const result = await api.compare(target, inspection);
        if (!current(request)) {
          if (!blocked(result)) revoke(result.review);
        } else if (deltaReview && remainingDeltaReview(deltaClock.current, inspection.review) === 0) {
          // Compare consumed the original ticket. A late reply cannot
          // repaint the redacted evidence or create another approval.
          ticket.current = undefined;
          if (!blocked(result)) revoke(result.review);
          tickDelta((n) => n + 1);
        } else if (blocked(result)) protect(result);
        else {
          const id = result.review;
          ticket.current = id ? () => api.dismiss(target, id) : undefined;
          setMeasured(result);
        }
      } else if (step === "keep" && api.keep && inspection && measured) {
        const receipt = await api.keep(target, inspection, measured);
        if (!current(request)) return;
        if (blocked(receipt)) protect(receipt);
        else close(receipt);
      } else if (step === "cancel" || step === "back") {
        await dismissTicket();
        if (!current(request)) return;
        if (step === "cancel") close();
        else reset();
      }
    } catch {
      if (current(request)) {
        if (step === "compare" || step === "keep") void dismissTicket()?.catch(() => {});
        close(step === "keep" || active === "keep" ? "uncertain" : "changed");
      }
    } finally {
      if (request === version.current) {
        pending.current = undefined;
        setBusy(undefined);
      }
    }
  }

  function choose(id: string) {
    setSelected(id);
    setProtection(undefined);
  }

  return { target, disabled, page, selected, busy, notice, inspection, measured, protection, accepted, opener, cancel,
    expired, choice, prompt, confirming, act, choose, setAccepted };
}
