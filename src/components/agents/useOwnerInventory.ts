// Share cancellation, focus and evidence expiry for the two owner-only
// kernel summaries. Review tokens and returned values stay source-specific.
import { useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import type { InventoryOwner, InventoryReview, OwnerAction } from "../../lib/orchestration/ownerInventory";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";

export interface InventoryPanelProps extends InventoryOwner {
  epoch: number;
  disabled: boolean;
}

interface Consent {
  title: string;
  message: string;
  confirmLabel: string;
}

export interface OwnerInventoryApi<K extends OwnerAction, Payload, Notice extends string> {
  action: K;
  review(owner: InventoryOwner): Promise<InventoryReview<K>>;
  disclose(plan: InventoryReview<K>): Promise<Payload>;
  compare(plan: InventoryReview<K>, remaining: number): Promise<number>;
  cancel(plan: InventoryReview<K>): Promise<void>;
  expired: Notice;
  unavailable: Notice;
  cancelled: Notice;
  failure(error: unknown): Notice;
}

export function useInventoryOwner(generation: string, action: OwnerAction) {
  const epoch = vault((s) => s.securityEpoch);
  const unlocked = vault((s) => s.state === "unlocked" && !s.requiresUnlock && !s.transitionPending);
  const subscriptionId = fleet((s) => s.subscriptionId);
  const enabled = fleet((s) => s.connected && !s.loading && s.windowLabel === "main"
    && s.generation === generation && s.capabilities.includes(action));
  if (!enabled || !unlocked || !subscriptionId) return null;
  return { generation, epoch, subscriptionId };
}

export function useOwnerInventory<K extends OwnerAction, Payload, Notice extends string>(
  { generation, subscriptionId, disabled, epoch }: InventoryPanelProps,
  api: OwnerInventoryApi<K, Payload, Notice>,
  consent: Consent,
) {
  type Review = InventoryReview<K>;
  type View =
    | { state: "idle"; notice?: Notice }
    | { state: "preparing" | "reading" }
    | { state: "visible"; data: Payload };
  interface Ticket {
    controller: AbortController;
    plan?: Review;
    deadline: number;
    monotonicDeadline: number;
    wallSeen: number;
    monotonicSeen: number;
    confirming?: boolean;
    expiry?: number;
    next?: number;
    timeout?: number;
  }

  const [view, setView] = useState<View>({ state: "idle" });
  const review = useRef<HTMLButtonElement>(null);
  const stop = useRef<HTMLButtonElement>(null);
  const clear = useRef<HTMLButtonElement>(null);
  const pending = useRef<Ticket | undefined>(undefined);
  const mounted = useRef(false);
  const restore = useRef(false);

  function authorized() {
    const state = fleet.getState();
    const auth = vault.getState();
    return mounted.current && state.connected && !state.loading && state.subscriptionId === subscriptionId
      && state.generation === generation && state.windowLabel === "main" && state.capabilities.includes(api.action)
      && auth.securityEpoch === epoch && auth.state === "unlocked" && !auth.requiresUnlock && !auth.transitionPending;
  }

  function retire() {
    const ticket = pending.current;
    pending.current = undefined;
    if (!ticket) return;
    window.clearTimeout(ticket.expiry);
    window.clearTimeout(ticket.next);
    window.clearTimeout(ticket.timeout);
    ticket.controller.abort();
    if (ticket.plan) void api.cancel(ticket.plan).catch(() => {});
  }

  function reset(notice?: Notice, focus = true) {
    const target = document.activeElement;
    const owned = pending.current?.confirming || !target || target === document.body
      || target === review.current || target === stop.current || target === clear.current;
    retire();
    if (mounted.current) {
      restore.current = focus && owned;
      setView({ state: "idle", notice });
    }
  }

  function timeLeft(ticket: Ticket) {
    return Math.min(ticket.deadline - ticket.wallSeen, ticket.monotonicDeadline - ticket.monotonicSeen);
  }

  function armExpiry(ticket: Ticket) {
    window.clearTimeout(ticket.expiry);
    ticket.expiry = window.setTimeout(() => {
      if (pending.current === ticket) reset(api.expired);
    }, Math.max(0, Math.ceil(timeLeft(ticket))));
  }

  function current(ticket: Ticket) {
    if (pending.current !== ticket || ticket.controller.signal.aborted) return false;
    if (!authorized() || document.hidden) {
      reset(undefined, false);
      return false;
    }
    const wall = Date.now();
    const monotonic = performance.now();
    // An earlier observed wall instant is never valid during this approval,
    // even if the clock catches up before the next request. The elapsed
    // deadline starts before obtaining the server offer and can only shrink.
    if (!Number.isFinite(wall) || !Number.isFinite(monotonic)
      || wall < ticket.wallSeen || monotonic < ticket.monotonicSeen) {
      reset(api.expired);
      return false;
    }
    ticket.wallSeen = wall;
    ticket.monotonicSeen = monotonic;
    const oldDeadline = ticket.monotonicDeadline;
    ticket.monotonicDeadline = Math.min(oldDeadline, monotonic + (ticket.deadline - wall));
    const remaining = timeLeft(ticket);
    if (!Number.isFinite(remaining) || remaining <= 0) {
      reset(api.expired);
      return false;
    }
    // A forward wall adjustment may shorten an already armed timer. Do
    // not leave the private snapshot visible until the old timer expires.
    if (ticket.monotonicDeadline < oldDeadline) armExpiry(ticket);
    return true;
  }

  function arm(ticket: Ticket) {
    if (!current(ticket)) return false;
    armExpiry(ticket);
    return true;
  }

  useLayoutEffect(() => {
    mounted.current = true;
    function leave() {
      if (pending.current) reset(undefined, false);
    }
    function hidden() {
      if (document.hidden) leave();
    }
    function recheckAuthority() {
      // A lock followed by an unlock in the same React batch must still
      // retire the old approval, as must a lost and restored capability.
      if (!authorized()) leave();
      else if (pending.current) current(pending.current);
    }
    const unsubscribe = fleet.subscribe(recheckAuthority);
    const unlock = vault.subscribe(recheckAuthority);
    window.addEventListener("blur", leave);
    window.addEventListener("pagehide", leave);
    document.addEventListener("visibilitychange", hidden);
    return () => {
      mounted.current = false;
      unsubscribe();
      unlock();
      window.removeEventListener("blur", leave);
      window.removeEventListener("pagehide", leave);
      document.removeEventListener("visibilitychange", hidden);
      retire();
    };
  }, [api, generation, subscriptionId, epoch]);

  useLayoutEffect(() => {
    if (view.state === "visible") clear.current?.focus();
    else if (view.state !== "idle") stop.current?.focus();
    else if (restore.current && !disabled) {
      restore.current = false;
      review.current?.focus();
    }
  }, [view, disabled]);

  function fail(ticket: Ticket, error: unknown) {
    if (current(ticket)) reset(api.failure(error));
  }

  function schedule(ticket: Ticket, plan: Review, remaining: number) {
    // Start the next comparison only after the current reply. Leave a
    // small margin for timer precision at the server's minimum interval.
    const delay = plan.intervalMs + 75;
    if (!current(ticket) || !remaining || delay >= timeLeft(ticket)) return;
    ticket.next = window.setTimeout(async () => {
      if (!current(ticket)) return;
      ticket.timeout = window.setTimeout(() => {
        if (current(ticket)) reset(api.unavailable);
      }, 2000);
      try {
        const left = await api.compare(plan, remaining);
        window.clearTimeout(ticket.timeout);
        if (current(ticket)) schedule(ticket, plan, left);
      } catch (error) {
        fail(ticket, error);
      }
    }, delay);
  }

  async function start() {
    if (disabled || pending.current || !authorized() || document.hidden) return;
    const wallSeen = Date.now();
    const monotonicSeen = performance.now();
    const ticket: Ticket = { controller: new AbortController(), wallSeen, monotonicSeen,
      deadline: wallSeen + 30000, monotonicDeadline: monotonicSeen + 30000 };
    pending.current = ticket;
    if (!arm(ticket)) return;
    setView({ state: "preparing" });
    try {
      const plan = await api.review({ generation, subscriptionId });
      if (!current(ticket)) {
        void api.cancel(plan).catch(() => {});
        return;
      }
      ticket.plan = plan;
      ticket.deadline = Math.min(ticket.deadline, plan.expiresAtMs);
      if (!arm(ticket)) return;
      ticket.confirming = true;
      const approved = await confirmAppDialog({
        ...consent,
        danger: true,
        signal: ticket.controller.signal,
      });
      if (!current(ticket)) return;
      if (!approved) return reset(api.cancelled);
      ticket.confirming = false;
      setView({ state: "reading" });
      const data = await api.disclose(plan);
      if (!current(ticket)) return;
      setView({ state: "visible", data });
      schedule(ticket, plan, plan.checkLimit);
    } catch (error) {
      fail(ticket, error);
    }
  }

  return { view, review, stop, clear, start, reset };
}
