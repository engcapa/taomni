import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { useLocale, useT } from "../../lib/i18n";
import {
  calculatorBinding, cancelRates, newRatesOperation, readRates, reviewRates,
  type RatesOperation, type RatesReview, type RatesSummary,
} from "../../lib/orchestration/calculatorRates";
import { PLUGIN_REGISTRY_CHANGED, subscribePluginRegistryChanges } from "../../lib/pluginRegistryEvents";
import { isTauriRuntime } from "../../lib/runtime";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";

interface Owner {
  generation: string;
  subscriptionId: string;
  epoch: number;
}
interface Pending {
  op: RatesOperation;
  timer?: ReturnType<typeof setTimeout>;
  phase: "verify" | "review" | "read" | "cancel";
}
type Notice = "ratesFailed" | "ratesExpired" | "ratesChanged" | "ratesUnknown" | "ratesTimeout" | "ratesDiscarded";
const allowed = (s: ReturnType<typeof fleet.getState>) => s.connected && !s.loading
  && s.page === "feed" && !s.newRunOpen && !s.settingsOpen
  && s.windowLabel === "main" && s.capabilities.includes("plugin.calculatorRates");
const unlocked = (s: ReturnType<typeof vault.getState>) =>
  s.state === "unlocked" && !s.transitionPending && !s.requiresUnlock;

function current(owner: Owner) {
  const state = fleet.getState();
  const auth = vault.getState();
  return !document.hidden && allowed(state) && unlocked(auth) && state.generation === owner.generation
    && state.subscriptionId === owner.subscriptionId && auth.securityEpoch === owner.epoch;
}

export function FleetCalculatorRates() {
  const generation = fleet((s) => s.generation);
  const subscriptionId = fleet((s) => allowed(s) ? s.subscriptionId : null);
  const epoch = vault((s) => unlocked(s) ? s.securityEpoch : null);
  if (!subscriptionId || !generation || epoch === null) return null;
  return <LocalRates key={JSON.stringify([generation, subscriptionId, epoch])}
    generation={generation} subscriptionId={subscriptionId} epoch={epoch} />;
}

function LocalRates(owner: Owner) {
  const t = useT();
  const { locale } = useLocale();
  const details = useId();
  const scope = useId();
  const [tracking, setTracking] = useState<boolean | null>(isTauriRuntime() ? null : true);
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState<Pending["phase"]>();
  const [review, setReview] = useState<RatesReview>();
  const [result, setResult] = useState<RatesSummary | null>();
  const [notice, setNotice] = useState<Notice>();
  const pending = useRef<Pending | null>(null);
  const expanded = useRef(false);
  const focus = useRef<HTMLButtonElement>(null);
  const moveFocus = useRef(false);
  const verifyButton = useRef<HTMLButtonElement>(null);
  const cancelButton = useRef<HTMLButtonElement>(null);
  const clearButton = useRef<HTMLButtonElement>(null);

  const detach = useCallback(() => {
    const previous = pending.current;
    pending.current = null;
    clearTimeout(previous?.timer);
    if (previous && previous.phase !== "cancel") {
      void cancelRates(previous.op).catch(() => {});
    }
  }, []);

  const discard = useCallback((reason?: Notice) => {
    if (cancelButton.current && document.activeElement === cancelButton.current) moveFocus.current = true;
    detach();
    setBusy(undefined);
    setReview(undefined);
    setResult(undefined);
    setNotice(reason);
  }, [detach]);

  useLayoutEffect(() => {
    // Synchronous invalidation also covers lock/unlock and subscription
    // replacement events batched into one React render.
    const check = () => {
      if (!current({ generation: owner.generation, subscriptionId: owner.subscriptionId, epoch: owner.epoch })) {
        expanded.current = false;
        discard();
        moveFocus.current = false;
        setOpen(false);
      }
    };
    const offFleet = fleet.subscribe(check);
    const offVault = vault.subscribe(check);
    document.addEventListener("visibilitychange", check);
    check();
    return () => {
      offFleet();
      offVault();
      document.removeEventListener("visibilitychange", check);
      expanded.current = false;
      detach();
    };
  }, [detach, discard, owner.generation, owner.subscriptionId, owner.epoch]);

  useEffect(() => {
    let live = true;
    let stop: (() => void) | undefined;
    function changed(slug?: string | null) {
      if (live && (!slug || slug === calculatorBinding.pluginSlug)) discard("ratesChanged");
    }
    const off = subscribePluginRegistryChanges(changed);
    if (isTauriRuntime()) {
      void listen<{ slug?: string | null }>(PLUGIN_REGISTRY_CHANGED, ({ payload }) => changed(payload?.slug))
        .then((unlisten) => {
          if (!live) return unlisten();
          stop = unlisten;
          setTracking(true);
        }).catch(() => { if (live) setTracking(false); });
    }
    return () => { live = false; stop?.(); off(); };
  }, [discard]);

  useLayoutEffect(() => {
    if (!open) return;
    const moved = () => { moveFocus.current = false; };
    document.addEventListener("focusin", moved, true);
    window.addEventListener("blur", moved);
    return () => {
      document.removeEventListener("focusin", moved, true);
      window.removeEventListener("blur", moved);
    };
  }, [open]);

  useLayoutEffect(() => {
    if (!open || busy || !moveFocus.current) return;
    moveFocus.current = false;
    // Moving focus to Cancel avoids approving a request with a held Enter key.
    (review ? cancelButton : result !== undefined ? clearButton : verifyButton).current?.focus();
  }, [open, busy, review, result, notice]);

  function usable(ticket: Pending) {
    return pending.current === ticket && current(owner) && tracking === true;
  }

  function guard(ticket: Pending, delay: number, reason: Notice) {
    clearTimeout(ticket.timer);
    ticket.timer = setTimeout(() => { if (usable(ticket)) discard(reason); }, Math.max(0, delay));
  }

  async function verify() {
    if (pending.current || !current(owner) || !tracking || !open || !expanded.current) return;
    let op: RatesOperation;
    try { op = newRatesOperation(owner.subscriptionId); } catch { setNotice("ratesFailed"); return; }
    const ticket: Pending = { op, phase: "verify" };
    moveFocus.current = true;
    pending.current = ticket;
    setNotice(undefined);
    setBusy(ticket.phase);
    guard(ticket, 15_000, "ratesTimeout");
    try {
      const offered = await reviewRates(op);
      if (!usable(ticket)) return;
      ticket.phase = "review";
      setReview(offered);
      setBusy(undefined);
      guard(ticket, offered.expiresAtMs - Date.now(), "ratesExpired");
    } catch {
      if (usable(ticket)) discard("ratesFailed");
    }
  }

  async function approve() {
    const ticket = pending.current;
    if (!ticket || !usable(ticket) || ticket.phase !== "review" || !review) return;
    if (Date.now() >= review.expiresAtMs) { discard("ratesExpired"); return; }
    moveFocus.current = true;
    ticket.phase = "read";
    setBusy(ticket.phase);
    guard(ticket, Math.min(15_000, review.expiresAtMs - Date.now()), "ratesTimeout");
    try {
      const answer = await readRates(ticket.op, review);
      if (!usable(ticket)) return;
      if (Date.now() >= review.expiresAtMs) { discard("ratesExpired"); return; }
      clearTimeout(ticket.timer);
      pending.current = null;
      setBusy(undefined);
      setReview(undefined);
      setResult(answer);
    } catch {
      if (usable(ticket)) discard("ratesFailed");
    }
  }

  async function cancel() {
    const previous = pending.current;
    if (!previous || !usable(previous) || previous.phase === "cancel") return;
    // Replace the ticket first. A result that races cancellation is ignored
    // even when the withdrawal acknowledgement itself is lost.
    clearTimeout(previous.timer);
    const ticket: Pending = { phase: "cancel", op: previous.op };
    moveFocus.current = true;
    pending.current = ticket;
    setReview(undefined);
    setBusy("cancel");
    guard(ticket, 5_000, "ratesUnknown");
    try {
      await cancelRates(ticket.op);
      if (usable(ticket)) discard("ratesDiscarded");
    } catch {
      if (usable(ticket)) discard("ratesUnknown");
    }
  }

  const busyText = busy === "verify" ? t("orchestration.ratesVerifying")
    : busy === "read" ? t("orchestration.ratesReading") : t("orchestration.ratesCancelling");
  const version = calculatorBinding.version;
  return (
    <section aria-label={t("orchestration.ratesTitle")} data-testid="fleet-rate-cache"
      onKeyDown={(event) => {
        if (event.key !== "Escape" || event.defaultPrevented || event.repeat || event.nativeEvent.isComposing
          || event.nativeEvent.keyCode === 229 || event.ctrlKey || event.altKey || event.metaKey || event.shiftKey
          || !event.currentTarget.contains(document.activeElement) || pending.current?.phase !== "review"
          || !usable(pending.current)) return;
        event.preventDefault();
        event.stopPropagation();
        void cancel();
      }}
      className="max-h-[36vh] min-w-0 shrink-0 overflow-y-auto border-b border-[var(--taomni-card-border)] px-4 py-1 text-xs">
      <Button data-testid="fleet-rate-toggle" ref={focus} aria-expanded={open} aria-controls={details}
        variant="ghost" onClick={() => {
          if (!current(owner) || expanded.current !== open) return;
          discard();
          expanded.current = !open;
          moveFocus.current = !open;
          setOpen(!open);
          if (open) focus.current?.focus();
        }}>
        {open ? t("orchestration.ratesCloseCache") : t("orchestration.ratesShowCache")}
      </Button>
      <div id={details} hidden={!open}>
        {open && <div className="space-y-2 pb-2">
          {!isTauriRuntime() && <p data-testid="fleet-rate-example">{t("orchestration.ratesFixture")}</p>}
          <p id={scope} data-testid="fleet-rate-scope">{t("orchestration.ratesScope", { version })}</p>
          {tracking === null && <p role="status">{t("orchestration.ratesTracking")}</p>}
          {tracking === false && <p role="alert">{t("orchestration.ratesUnavailable")}</p>}
          {review && <div className="space-y-1" data-testid="fleet-rate-review">
            <p>{t("orchestration.ratesConsent")}</p>
            <p data-testid="fleet-rate-binding" className="break-all font-mono text-[var(--taomni-text-muted)]">
              {calculatorBinding.moduleId} · {version} · {calculatorBinding.command} · {calculatorBinding.operationKind} · fs.dataDir
            </p>
            <p>{t("orchestration.ratesUntil", { time: new Date(review.expiresAtMs).toLocaleTimeString(locale) })}</p>
          </div>}
          {busy && <p role="status" data-testid="fleet-rate-progress">{busyText}</p>}
          {notice && <p data-testid="fleet-rate-notice" data-outcome={notice}
            role={notice === "ratesDiscarded" ? "status" : "alert"}>
            {t("orchestration." + notice, { version })}
          </p>}
          {result !== undefined && <p role="status" data-testid="fleet-rate-result" data-usable={result !== null}>
            {result === null ? t("orchestration.ratesEmpty") : t("orchestration.ratesCacheDate",
              { base: result.base, date: result.date, count: result.currencyCount })}
          </p>}
          <div className="flex flex-wrap items-center justify-end gap-2">
            {(busy || review) && <Button data-testid="fleet-rate-cancel" ref={cancelButton}
              busy={busy === "cancel"} onClick={() => void cancel()}>{t("orchestration.ratesCancel")}</Button>}
            {result !== undefined ? <Button ref={clearButton} data-testid="fleet-rate-clear" onClick={() => { moveFocus.current = true; discard(); }}>
              {t("orchestration.ratesClear")}
            </Button> : review ? <Button data-testid="fleet-rate-confirm" busy={busy === "read"}
              onClick={() => void approve()}>{t("orchestration.ratesRead")}</Button> :
              <Button data-testid="fleet-rate-verify" ref={verifyButton} busy={busy === "verify"}
                disabled={!tracking || !!busy} aria-describedby={scope}
                onClick={() => void verify()}>{t("orchestration.ratesVerify")}</Button>}
          </div>
        </div>}
      </div>
    </section>
  );
}
