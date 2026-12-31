import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { getLocale, useT } from "../../lib/i18n";
import {
  cancelModuleReview, enableModule, inspectModule, moduleActivationCapability, modulesForActivation,
  nextActivation, reviewModule, sameModule, targetAllowed,
  type ActivationBinding, type ActivationTarget, type ModuleEvidence, type ModuleReview,
} from "../../lib/orchestration/moduleActivation";
import { PLUGIN_REGISTRY_CHANGED, subscribePluginRegistryChanges } from "../../lib/pluginRegistryEvents";
import { isTauriRuntime } from "../../lib/runtime";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";

const labels = {
  ready: "orchestration.moduleActivationReady",
  checking: "orchestration.moduleActivationChecking",
  disabled: "orchestration.moduleActivationDisabled",
  enabled: "orchestration.moduleActivationEnabled",
  reviewing: "orchestration.moduleActivationReviewing",
  waiting: "orchestration.moduleActivationWaiting",
  submitting: "orchestration.moduleActivationSubmitting",
  cancelling: "orchestration.moduleActivationCancelling",
  cancelled: "orchestration.moduleActivationCancelled",
  activated: "orchestration.moduleActivationActivated",
  unavailable: "orchestration.moduleActivationUnavailable",
  changed: "orchestration.moduleActivationChanged",
  expired: "orchestration.moduleActivationExpired",
  interrupted: "orchestration.moduleActivationInterrupted",
  unconfirmed: "orchestration.moduleActivationUnconfirmed",
  cancelLost: "orchestration.moduleActivationCancelLost",
  observer: "orchestration.moduleActivationObserver",
} as const;

type Status = keyof typeof labels;
type Owner = { generation: string; subscriptionId: string; epoch: number };
interface Pending {
  binding: ActivationBinding;
  step: "checking" | "reviewing" | "waiting" | "submitting" | "cancelling";
  timer?: ReturnType<typeof setTimeout>;
}
const subscriber = (s: ReturnType<typeof fleet.getState>) => s.connected && !s.loading && s.page === "feed"
  && !s.settingsOpen && !s.newRunOpen && s.windowLabel === "main" && s.capabilities.includes(moduleActivationCapability)
  ? s.subscriptionId : null;
const security = (s: ReturnType<typeof vault.getState>) =>
  s.state === "unlocked" && !s.transitionPending && !s.requiresUnlock ? s.securityEpoch : null;

function current(owner: Owner) {
  const store = fleet.getState();
  return subscriber(store) === owner.subscriptionId && store.generation === owner.generation
    && security(vault.getState()) === owner.epoch;
}

export function FleetModuleActivation() {
  const generation = fleet((s) => s.generation);
  const subscriptionId = fleet(subscriber);
  const epoch = vault(security);
  if (!generation || !subscriptionId || epoch === null) return null;
  return <ModulePanel key={JSON.stringify([generation, subscriptionId, epoch])}
    generation={generation} subscriptionId={subscriptionId} epoch={epoch} />;
}

function ModulePanel({ generation, subscriptionId, epoch }: Owner) {
  const owner = { generation, subscriptionId, epoch };
  const t = useT();
  const panel = useId();
  const scope = useId();
  const consent = useId();
  const [open, setOpen] = useState(false);
  const [tracking, setTracking] = useState<boolean | null>(isTauriRuntime() ? null : true);
  const [module, setModule] = useState<ActivationTarget | "">("");
  const [status, setStatus] = useState<Status>("ready");
  const [evidence, setEvidence] = useState<ModuleEvidence>();
  const [review, setReview] = useState<ModuleReview>();
  const [confirmed, setConfirmed] = useState(false);
  const selected = useRef<ActivationTarget | "">("");
  const active = useRef<Pending | null>(null);
  const focusNext = useRef(false);
  const area = useRef<HTMLElement>(null);
  const toggle = useRef<HTMLButtonElement>(null);
  const select = useRef<HTMLSelectElement>(null);
  const check = useRef<HTMLButtonElement>(null);
  const prepare = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const historical = useRef(false);

  const detach = useCallback(() => {
    const previous = active.current;
    active.current = null;
    clearTimeout(previous?.timer);
    if (previous && (previous.step === "waiting" || previous.step === "reviewing")) {
      void cancelModuleReview(previous.binding).catch(() => undefined);
    }
  }, []);

  const reset = useCallback((next: Status, saved?: ModuleEvidence) => {
    detach();
    historical.current = next === "unconfirmed" || next === "activated";
    setEvidence(saved);
    setConfirmed(false);
    setReview(undefined);
    setStatus(next);
  }, [detach]);

  useLayoutEffect(() => {
    const ownerNow = { generation, subscriptionId, epoch };
    const revoke = () => {
      if (current(ownerNow)) return;
      reset("ready");
      setOpen(false);
      selected.current = "";
      setModule("");
    };
    const stopFleet = fleet.subscribe(revoke);
    const stopVault = vault.subscribe(revoke);
    return () => { stopFleet(); stopVault(); detach(); };
  }, [generation, subscriptionId, epoch, reset, detach]);

  useEffect(() => {
    if (!open) return;
    let live = true;
    let unlisten: (() => void) | undefined;
    const changed = (slug?: string | null) => {
      if (!live || !selected.current || (slug && selected.current !== slug)) return;
      // Our own publish invalidates the registry before its signed readback.
      // The final receipt only describes that check. It cannot start an action.
      if (active.current?.step === "submitting" || historical.current) return;
      reset("changed");
    };
    const off = subscribePluginRegistryChanges(changed);
    if (isTauriRuntime()) {
      setTracking(null);
      void listen<{ slug?: string | null }>(PLUGIN_REGISTRY_CHANGED, (event) => changed(event.payload?.slug))
        .then((stop) => {
          if (!live) { stop(); return; }
          unlisten = stop;
          setTracking(true);
        }).catch(() => {
          if (live) { setTracking(false); reset("observer"); }
        });
    }
    return () => { live = false; unlisten?.(); off(); };
  }, [open, reset]);

  useLayoutEffect(() => {
    if (!open) return;
    const moved = () => { focusNext.current = false; };
    const hidden = () => {
      if (!document.hidden) return;
      if (active.current?.step === "submitting") reset("unconfirmed");
      else if (!historical.current) reset("interrupted");
    };
    document.addEventListener("focusin", moved, true);
    document.addEventListener("visibilitychange", hidden);
    window.addEventListener("blur", moved);
    return () => {
      document.removeEventListener("focusin", moved, true);
      document.removeEventListener("visibilitychange", hidden);
      window.removeEventListener("blur", moved);
    };
  }, [open, reset]);

  const busy = status === "submitting" || status === "checking" || status === "reviewing" || status === "cancelling";
  useLayoutEffect(() => {
    if (!open || !focusNext.current || busy) return;
    focusNext.current = false;
    const dest = status === "waiting" ? cancel : status === "disabled" ? prepare : !module ? select : check;
    dest.current?.focus();
  }, [open, status, busy, module]);

  function usable(work: Pending) {
    return active.current === work && current(owner) && tracking === true && open;
  }

  function expire(work: Pending, delay: number, next: Status) {
    clearTimeout(work.timer);
    work.timer = setTimeout(() => {
      if (usable(work)) {
        focusNext.current = !!area.current?.contains(document.activeElement);
        reset(next);
      }
    }, Math.max(0, delay));
  }

  async function inspect(preview: boolean) {
    if (!module || !open || active.current || !tracking || !current(owner)) return;
    if (preview && (!evidence || status !== "disabled")) return;
    let binding: ActivationBinding;
    try { binding = nextActivation(generation, subscriptionId, module); }
    catch { reset("unavailable"); return; }
    const work: Pending = { binding, step: preview ? "reviewing" : "checking" };
    active.current = work;
    historical.current = false;
    focusNext.current = true;
    setStatus(work.step);
    setEvidence(undefined);
    setConfirmed(false);
    expire(work, 30_000, "unavailable");
    try {
      const result = await (preview ? reviewModule(binding) : inspectModule(binding));
      if (!usable(work)) return;
      if (result.status === "review") {
        if (!evidence || !sameModule(result.package, evidence)) { reset("changed"); return; }
        work.step = "waiting";
        setStatus("waiting");
        setReview(result);
        setEvidence(result.package);
        expire(work, result.expiresAtMs - Date.now(), "expired");
        return;
      }
      clearTimeout(work.timer);
      active.current = null;
      if (result.status === "unavailable") reset("unavailable");
      else if (preview) reset("changed");
      else reset(result.status, result.package);
    } catch {
      if (usable(work)) reset("unavailable");
    }
  }

  async function withdraw() {
    const previous = active.current;
    if (!previous || !usable(previous) || (previous.step !== "waiting" && previous.step !== "reviewing")) return;
    clearTimeout(previous.timer);
    const work: Pending = { binding: previous.binding, step: "cancelling" };
    active.current = work;
    focusNext.current = true;
    setStatus("cancelling");
    setReview(undefined);
    setConfirmed(false);
    setEvidence(undefined);
    expire(work, 5_000, "cancelLost");
    try {
      await cancelModuleReview(work.binding);
      if (usable(work)) reset("cancelled");
    } catch {
      if (usable(work)) reset("cancelLost");
    }
  }

  async function submit() {
    const work = active.current;
    if (!work || work.step !== "waiting" || !usable(work) || !review || !confirmed) return;
    if (review.expiresAtMs <= Date.now()) { reset("expired"); return; }
    work.step = "submitting";
    focusNext.current = true;
    setStatus("submitting");
    expire(work, 30_000, "unconfirmed");
    try {
      const result = await enableModule(work.binding, review, confirmed);
      if (usable(work)) reset("activated", result.package);
    } catch {
      if (usable(work)) reset("unconfirmed");
    }
  }

  const target = module ? modulesForActivation[module] : undefined;
  return (
    <section ref={area} data-testid="fleet-module" aria-label={t("orchestration.moduleActivationTitle")}
      onKeyDown={(e) => {
        if (!review || busy || e.key !== "Escape" || e.defaultPrevented || e.repeat
          || e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229
          || e.ctrlKey || e.altKey || e.metaKey || e.shiftKey || !e.currentTarget.contains(document.activeElement)) return;
        e.preventDefault();
        e.stopPropagation();
        void withdraw();
      }}
      className="max-h-[42vh] min-w-0 shrink-0 overflow-y-auto border-b border-[var(--taomni-card-border)] px-4 py-1 text-xs">
      <Button ref={toggle} data-testid="fleet-module-toggle" aria-expanded={open} aria-controls={panel}
        variant="ghost" disabled={status === "submitting"} onClick={() => {
          reset("ready");
          selected.current = "";
          setModule("");
          if (!open && isTauriRuntime()) setTracking(null);
          focusNext.current = !open;
          setOpen(!open);
          if (open) toggle.current?.focus();
        }}>
        {t(open ? "orchestration.moduleActivationClose" : "orchestration.moduleActivationOpen")}
      </Button>
      <div id={panel} hidden={!open}>
        {open && <div className="space-y-2 pb-2">
          {!isTauriRuntime() && <p data-testid="fleet-module-example">{t("orchestration.moduleActivationExample")}</p>}
          <p id={scope} data-testid="fleet-module-scope">{t("orchestration.moduleActivationScope")}</p>
          <div className="flex flex-wrap items-end gap-2">
            <label className="grid min-w-0 gap-1">{t("orchestration.moduleActivationTarget")}
              <select ref={select} className="taomni-input" data-testid="fleet-module-target"
                value={module} disabled={busy || !!review} aria-describedby={scope} onChange={(e) => {
                  if (active.current) return;
                  const value = e.currentTarget.value;
                  selected.current = targetAllowed(value) ? value : "";
                  setModule(selected.current);
                  reset(tracking === false ? "observer" : "ready");
                }}>
                <option value="">{t("orchestration.moduleActivationPick")}</option>
                {Object.entries(modulesForActivation).map(([slug, m]) =>
                  <option key={slug} value={slug}>{m.name} {m.version}</option>)}
              </select>
            </label>
            <Button ref={check} busy={status === "checking"} data-testid="fleet-module-check"
              disabled={busy || !!review || !module || !tracking} onClick={() => void inspect(false)}>
              {t("orchestration.moduleActivationCheck")}
            </Button>
            <Button ref={prepare} busy={status === "reviewing"} data-testid="fleet-module-review"
              disabled={status !== "disabled" || !tracking} onClick={() => void inspect(true)}>
              {t("orchestration.moduleActivationReview")}
            </Button>
          </div>
          <p role="status" data-outcome={status} aria-live="polite" aria-atomic="true" data-testid="fleet-module-status">
            {t(labels[status])}
          </p>
          {evidence && target && <div className="space-y-1 rounded border border-[var(--taomni-card-border)] p-2">
            <p className="break-all font-medium" data-testid="fleet-module-identity">
              {t("orchestration.moduleActivationIdentity", { id: evidence.moduleId, version: evidence.version })}
            </p>
            <p>{t("orchestration.moduleActivationDigest")}</p>
            <code className="block break-all" data-testid="fleet-module-digest">{evidence.archiveSha256}</code>
            <p id={consent} data-testid="fleet-module-permission">{t("orchestration.moduleActivationPermission")}</p>
            <p data-testid="fleet-module-detail">
              {t(module === "taoffice-pdf" ? "orchestration.moduleActivationPdf" : "orchestration.moduleActivationImage")}
            </p>
          </div>}
          {review && target && <>
            <p data-testid="fleet-module-deadline">
              {t("orchestration.moduleActivationUntil", { time: new Date(review.expiresAtMs).toLocaleString(getLocale()) })}
            </p>
            <label className="flex min-h-6 items-start gap-2">
              <input type="checkbox" className="taomni-checkbox" data-testid="fleet-module-confirm" checked={confirmed}
                aria-describedby={consent} disabled={busy} onChange={(e) => setConfirmed(e.currentTarget.checked)} />
              <span>{t("orchestration.moduleActivationConsent", { name: target.name, version: target.version })}</span>
            </label>
          </>}
          {(review || status === "reviewing" || status === "cancelling") && <div className="flex flex-wrap gap-2">
            <Button ref={cancel} busy={status === "cancelling"} disabled={status === "submitting"}
              data-testid="fleet-module-cancel" onClick={() => void withdraw()}>
              {t("orchestration.moduleActivationCancel")}
            </Button>
            {review && <Button busy={status === "submitting"} disabled={busy || !confirmed}
              data-testid="fleet-module-enable" onClick={() => void submit()}>
              {t("orchestration.moduleActivationAllow")}
            </Button>}
          </div>}
        </div>}
      </div>
    </section>
  );
}
