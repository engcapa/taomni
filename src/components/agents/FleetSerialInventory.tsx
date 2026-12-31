import { useId, useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import {
  cancelSerial, compareSerial, listSerial, reviewSerial, SerialFailure,
  type SerialProblem, type SerialReview,
} from "../../lib/orchestration/serialInventory";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";

type Props = { generation: string; disabled: boolean };
type Notice = SerialProblem | "serialCancelled" | "serialCleared";
type View =
  | { state: "idle"; notice?: Notice }
  | { state: "preparing" | "reading" }
  | { state: "visible"; names: string[] };
interface Ticket {
  controller: AbortController;
  plan?: SerialReview;
  deadline: number;
  confirming?: boolean;
  expiry?: number;
  next?: number;
  timeout?: number;
}

export function FleetSerialInventory(props: Props) {
  const epoch = vault((s) => s.securityEpoch);
  const unlocked = vault((s) => s.state === "unlocked" && !s.requiresUnlock && !s.transitionPending);
  const subscriptionId = fleet((s) => s.subscriptionId);
  const enabled = fleet((s) => s.connected && !s.loading && s.windowLabel === "main"
    && s.generation === props.generation && s.capabilities.includes("serial.list"));
  if (!enabled || !unlocked || !subscriptionId) return null;
  return <Panel {...props} key={epoch + "/" + subscriptionId} epoch={epoch} subscriptionId={subscriptionId} />;
}

function Panel({ generation, subscriptionId, disabled, epoch }: Props & { subscriptionId: string; epoch: number }) {
  const t = useT();
  const hint = useId();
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
      && state.generation === generation && state.windowLabel === "main" && state.capabilities.includes("serial.list")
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
    if (ticket.plan) void cancelSerial(ticket.plan).catch(() => {});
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

  function current(ticket: Ticket) {
    if (pending.current !== ticket || ticket.controller.signal.aborted) return false;
    if (!authorized() || document.hidden) {
      reset(undefined, false);
      return false;
    }
    if (Date.now() >= ticket.deadline) {
      reset("serialExpired");
      return false;
    }
    return true;
  }

  function arm(ticket: Ticket) {
    window.clearTimeout(ticket.expiry);
    ticket.expiry = window.setTimeout(() => {
      if (pending.current === ticket) reset("serialExpired");
    }, Math.max(0, ticket.deadline - Date.now()));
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
  }, [generation, subscriptionId, epoch]);

  useLayoutEffect(() => {
    if (view.state === "visible") clear.current?.focus();
    else if (view.state !== "idle") stop.current?.focus();
    else if (restore.current && !disabled) {
      restore.current = false;
      review.current?.focus();
    }
  }, [view, disabled]);

  function fail(ticket: Ticket, error: unknown) {
    if (current(ticket)) reset(error instanceof SerialFailure ? error.problem : "serialUnavailable");
  }

  function schedule(ticket: Ticket, plan: SerialReview, remaining: number) {
    // Start the next comparison only after the current reply. Leave a
    // small margin for timer precision at the server's minimum interval.
    const delay = plan.intervalMs + 75;
    if (!remaining || Date.now() + delay >= ticket.deadline) return;
    ticket.next = window.setTimeout(async () => {
      if (!current(ticket)) return;
      ticket.timeout = window.setTimeout(() => {
        if (current(ticket)) reset("serialUnavailable");
      }, 2000);
      try {
        const left = await compareSerial(plan, remaining);
        window.clearTimeout(ticket.timeout);
        if (current(ticket)) schedule(ticket, plan, left);
      } catch (error) {
        fail(ticket, error);
      }
    }, delay);
  }

  async function start() {
    if (disabled || pending.current || !authorized() || document.hidden) return;
    const ticket: Ticket = { controller: new AbortController(), deadline: Date.now() + 30000 };
    pending.current = ticket;
    arm(ticket);
    setView({ state: "preparing" });
    try {
      const plan = await reviewSerial({ generation, subscriptionId });
      if (!current(ticket)) {
        void cancelSerial(plan).catch(() => {});
        return;
      }
      ticket.plan = plan;
      ticket.deadline = Math.min(ticket.deadline, plan.expiresAtMs);
      arm(ticket);
      ticket.confirming = true;
      const approved = await confirmAppDialog({
        title: t("orchestration.serialConsentTitle"),
        message: t("orchestration.serialConsent"),
        confirmLabel: t("orchestration.serialConfirm"),
        danger: true,
        signal: ticket.controller.signal,
      });
      if (!current(ticket)) return;
      if (!approved) return reset("serialCancelled");
      ticket.confirming = false;
      setView({ state: "reading" });
      const names = await listSerial(plan);
      if (!current(ticket)) return;
      setView({ state: "visible", names });
      schedule(ticket, plan, plan.checkLimit);
    } catch (error) {
      fail(ticket, error);
    }
  }

  return (
    <section className="space-y-2 border-t border-[var(--taomni-card-border)] pt-3">
      <h3 className="font-medium text-[var(--taomni-text)]">{t("orchestration.serialTitle")}</h3>
      <p id={hint} className="text-[var(--taomni-text-muted)]" data-testid="fleet-serial-scope">
        {t("orchestration.serialDescription")}
      </p>
      <div className="flex flex-wrap items-center gap-2">
        <Button ref={review} data-testid="fleet-serial-review" aria-describedby={hint}
          busy={view.state === "preparing" || view.state === "reading"}
          disabled={disabled || view.state !== "idle"} onClick={() => void start()}>
          {t("orchestration.serialReview")}
        </Button>
        {(view.state === "preparing" || view.state === "reading") && (
          <Button ref={stop} data-testid="fleet-serial-cancel" onClick={() => reset("serialCancelled")}>
            {t("orchestration.serialCancel")}
          </Button>
        )}
        {view.state === "visible" && (
          <Button ref={clear} data-testid="fleet-serial-clear" onClick={() => reset("serialCleared")}>
            {t("orchestration.serialClear")}
          </Button>
        )}
      </div>
      {view.state === "preparing" && <p role="status">{t("orchestration.serialPreparing")}</p>}
      {view.state === "reading" && <p role="status">{t("orchestration.serialReading")}</p>}
      {view.state === "idle" && view.notice && (
        <p role="status" className="select-text" data-testid="fleet-serial-status">
          {t(`orchestration.${view.notice}`)}
        </p>
      )}
      {view.state === "visible" && (
        <div data-testid="fleet-serial-names" className="space-y-1 select-text break-all" aria-live="polite">
          <p>{t("orchestration.serialSnapshot")}</p>
          {view.names.length === 0 ? <p>{t("orchestration.serialEmpty")}</p> :
            <ul className="taomni-mono space-y-1">
              {view.names.map((name) => <li key={name}><bdi>{name}</bdi></li>)}
            </ul>}
        </div>
      )}
    </section>
  );
}
