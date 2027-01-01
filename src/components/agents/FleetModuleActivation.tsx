import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { getLocale, useT } from "../../lib/i18n";
import {
  cancelEditorDisable, disableEditor, editorReviewCapabilities, reviewEditorDisable,
  cancelPdfDisable, disablePdf, pdfReviewCapability, reviewPdfDisable,
  cancelImageDisable, disableImage, imageReviewCapability, reviewImageDisable, type DisableReview,
  cancelModuleReview, enableModule, inspectModule, moduleActivationCapability, modulesForActivation,
  nextActivation, reviewModule, sameModule, targetAllowed, visioActivationCapability,
  wordActivationCapability, pptActivationCapability,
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
  alreadyUsed: "orchestration.moduleDisableUsed",
  exclusiveRequired: "orchestration.moduleDisableExclusive",
  busy: "orchestration.moduleDisableBusy",
  disableCancelled: "orchestration.moduleDisableCancelled",
  disableCancelLost: "orchestration.moduleDisableCancelLost",
  disableUnconfirmed: "orchestration.moduleDisableUnconfirmed",
  deactivated: "orchestration.moduleDisableVerified",
} as const;

type Status = keyof typeof labels;
type Owner = { generation: string; subscriptionId: string; epoch: number; imageReview: boolean; editors: string; editorReviews: string };
interface Pending {
  binding: ActivationBinding;
  disabling: boolean;
  step: "checking" | "reviewing" | "waiting" | "submitting" | "cancelling";
  timer?: ReturnType<typeof setTimeout>;
}
const imageCapability = (s: ReturnType<typeof fleet.getState>) => s.capabilities.includes(imageReviewCapability);
const editorCapabilities = {
  "taoffice-visio": visioActivationCapability,
  "taoffice-word": wordActivationCapability,
  "taoffice-ppt": pptActivationCapability,
} as const;
// Use a stable value for the subscription, including each optional capability in the review identity.
const enabledEditors = (s: ReturnType<typeof fleet.getState>) => Object.entries(editorCapabilities)
  .filter(([, capability]) => s.capabilities.includes(capability)).map(([slug]) => slug).join(" ");
const reviewCapabilities = { ...editorReviewCapabilities, "taoffice-pdf": pdfReviewCapability };
const reviewedEditors = (s: ReturnType<typeof fleet.getState>) => Object.entries(reviewCapabilities)
  .filter(([, capability]) => s.capabilities.includes(capability)).map(([slug]) => slug).join(" ");
const offered = (slug: string, editors: string) => slug === "taoffice-image" || slug === "taoffice-pdf"
  || editors.split(" ").includes(slug);
function withdrawReview(work: Pending) {
  if (!work.disabling) return cancelModuleReview(work.binding);
  if (work.binding.module === "taoffice-pdf") return cancelPdfDisable(work.binding);
  return work.binding.module === "taoffice-image" ? cancelImageDisable(work.binding) : cancelEditorDisable(work.binding);
}

const subscriber = (s: ReturnType<typeof fleet.getState>) => s.connected && !s.loading && s.page === "feed"
  && !s.settingsOpen && !s.newRunOpen && s.windowLabel === "main" && s.capabilities.includes(moduleActivationCapability)
  ? s.subscriptionId : null;
const security = (s: ReturnType<typeof vault.getState>) =>
  s.state === "unlocked" && !s.transitionPending && !s.requiresUnlock ? s.securityEpoch : null;

function current(owner: Owner) {
  const store = fleet.getState();
  return subscriber(store) === owner.subscriptionId && store.generation === owner.generation
    && imageCapability(store) === owner.imageReview && enabledEditors(store) === owner.editors
    && reviewedEditors(store) === owner.editorReviews && security(vault.getState()) === owner.epoch;
}

export function FleetModuleActivation() {
  const generation = fleet((s) => s.generation);
  const subscriptionId = fleet(subscriber);
  const epoch = vault(security);
  const imageReview = fleet(imageCapability);
  const editors = fleet(enabledEditors);
  const editorReviews = fleet(reviewedEditors);
  if (!generation || !subscriptionId || epoch === null) return null;
  return <ModulePanel key={JSON.stringify([generation, subscriptionId, epoch, imageReview, editors, editorReviews])}
    generation={generation} subscriptionId={subscriptionId} epoch={epoch} imageReview={imageReview} editors={editors} editorReviews={editorReviews} />;
}

function ModulePanel({ generation, subscriptionId, epoch, imageReview, editors, editorReviews }: Owner) {
  const owner = { generation, subscriptionId, epoch, imageReview, editors, editorReviews };
  const t = useT();
  const panel = useId();
  const scope = useId();
  const consent = useId();
  const scopeDisable = useId();
  const [open, setOpen] = useState(false);
  const [tracking, setTracking] = useState<boolean | null>(isTauriRuntime() ? null : true);
  const [module, setModule] = useState<ActivationTarget | "">("");
  const [status, setStatus] = useState<Status>("ready");
  const [evidence, setEvidence] = useState<ModuleEvidence>();
  const [review, setReview] = useState<ModuleReview | DisableReview>();
  const [disabling, setDisabling] = useState(false);
  const [exclusive, setExclusive] = useState(false);
  const [confirmed, setConfirmed] = useState(false);
  const selected = useRef<ActivationTarget | "">("");
  const active = useRef<Pending | null>(null);
  const focusNext = useRef(false);
  const area = useRef<HTMLElement>(null);
  const toggle = useRef<HTMLButtonElement>(null);
  const select = useRef<HTMLSelectElement>(null);
  const check = useRef<HTMLButtonElement>(null);
  const prepare = useRef<HTMLButtonElement>(null);
  const prepareDisable = useRef<HTMLButtonElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const historical = useRef(false);

  const detach = useCallback(() => {
    const previous = active.current;
    active.current = null;
    clearTimeout(previous?.timer);
    if (previous && (previous.step === "waiting" || previous.step === "reviewing")) {
      void withdrawReview(previous).catch(() => undefined);
    }
  }, []);

  const reset = useCallback((next: Status, saved?: ModuleEvidence) => {
    detach();
    historical.current = next === "unconfirmed" || next === "activated"
      || next === "disableUnconfirmed" || next === "deactivated";
    setDisabling(false);
    setEvidence(saved);
    setExclusive(false);
    setConfirmed(false);
    setReview(undefined);
    setStatus(next);
  }, [detach]);

  useLayoutEffect(() => {
    const ownerNow = { generation, subscriptionId, epoch, imageReview, editors, editorReviews };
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
  }, [generation, subscriptionId, epoch, imageReview, editors, editorReviews, reset, detach]);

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
      if (active.current?.step === "submitting") reset(active.current.disabling ? "disableUnconfirmed" : "unconfirmed");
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

  const canReviewEditor = !!module && offered(module, editors) && editorReviews.split(" ").includes(module);
  const canDisable = (imageReview && module === "taoffice-image") || canReviewEditor;
  const hasReview = imageReview || !!editorReviews;
  const busy = status === "submitting" || status === "checking" || status === "reviewing" || status === "cancelling";
  useLayoutEffect(() => {
    if (!open || !focusNext.current || busy) return;
    focusNext.current = false;
    const dest = status === "waiting" ? cancel : status === "disabled" ? prepare
      : status === "enabled" && canDisable ? prepareDisable : !module ? select : check;
    dest.current?.focus();
  }, [open, status, busy, module, canDisable]);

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

  async function inspect(action: "inspect" | "enable" | "disable") {
    const preview = action !== "inspect";
    const disable = action === "disable";
    if (!module || !open || active.current || !tracking || !current(owner)) return;
    if (preview && (!evidence || status !== (disable ? "enabled" : "disabled"))) return;
    if ((disable && !canDisable) || !offered(module, editors)) return;
    let binding: ActivationBinding;
    try { binding = nextActivation(generation, subscriptionId, module); }
    catch { reset("unavailable"); return; }
    const work: Pending = { binding, disabling: disable, step: preview ? "reviewing" : "checking" };
    setDisabling(disable);
    active.current = work;
    historical.current = false;
    focusNext.current = true;
    setStatus(work.step);
    setEvidence(undefined);
    setExclusive(false);
    setConfirmed(false);
    expire(work, 30_000, "unavailable");
    try {
      const requestDisable = module === "taoffice-pdf" ? reviewPdfDisable
        : canReviewEditor ? reviewEditorDisable : reviewImageDisable;
      const result = await (disable ? requestDisable(binding)
        : preview ? reviewModule(binding) : inspectModule(binding));
      if (!usable(work)) return;
      if (result.status === "review" || result.status === "reviewDisable" ||
          result.status === "reviewDisableEditor" || result.status === "reviewDisablePdf") {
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
      if (!("package" in result)) reset(result.status);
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
    const work: Pending = { binding: previous.binding, disabling: previous.disabling, step: "cancelling" };
    active.current = work;
    focusNext.current = true;
    setStatus("cancelling");
    setReview(undefined);
    setExclusive(false);
    setConfirmed(false);
    setEvidence(undefined);
    const failed = work.disabling ? "disableCancelLost" : "cancelLost";
    expire(work, 5_000, failed);
    try {
      await withdrawReview(work);
      if (usable(work)) reset(work.disabling ? "disableCancelled" : "cancelled");
    } catch {
      if (usable(work)) reset(failed);
    }
  }

  async function submit(intent: "review" | DisableReview["status"]) {
    const work = active.current;
    if (!work || work.step !== "waiting" || !usable(work) || !review || !confirmed) return;
    if (review.status !== intent || work.disabling !== (intent !== "review")) return;
    if (work.disabling && (!canDisable || !exclusive)) return;
    if (review.expiresAtMs <= Date.now()) { reset("expired"); return; }
    work.step = "submitting";
    focusNext.current = true;
    setStatus("submitting");
    const failed = work.disabling ? "disableUnconfirmed" : "unconfirmed";
    expire(work, 30_000, failed);
    try {
      const commitDisable = review.status === "reviewDisablePdf" ? disablePdf
        : review.status === "reviewDisableEditor" ? disableEditor : disableImage;
      const result = review.status === "review"
        ? await enableModule(work.binding, review, confirmed)
        : await commitDisable(work.binding, review, exclusive, confirmed);
      if (usable(work)) reset(result.status === "activated" ? "activated" : "deactivated", result.package);
    } catch {
      if (usable(work)) reset(failed);
    }
  }

  const target = module ? modulesForActivation[module] : undefined;
  const statusLabel = canReviewEditor && status === "alreadyUsed" ? "orchestration.moduleEditorUsed"
    : canReviewEditor && status === "busy" ? "orchestration.moduleEditorBusy"
    : canReviewEditor && status === "disableUnconfirmed" ? "orchestration.moduleEditorUnconfirmed"
    : canReviewEditor && disabling && status === "reviewing" ? "orchestration.moduleEditorReviewing"
    : canReviewEditor && disabling && status === "submitting" ? "orchestration.moduleEditorSubmitting"
    : disabling && status === "reviewing" ? "orchestration.moduleDisableReviewing"
    : disabling && status === "waiting" ? "orchestration.moduleDisableWaiting"
    : disabling && status === "submitting" ? "orchestration.moduleDisableSubmitting"
    : canDisable && status === "enabled" ? "orchestration.moduleDisableEnabled"
    : hasReview && status === "ready" ? "orchestration.moduleReviewReady"
    : hasReview && status === "unavailable" ? "orchestration.moduleReviewUnavailable"
    : labels[status];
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
        {t(open ? "orchestration.moduleActivationClose"
          : hasReview ? "orchestration.moduleReviewBoth" : "orchestration.moduleActivationOpen")}
      </Button>
      <div id={panel} hidden={!open}>
        {open && <div className="space-y-2 pb-2">
          {!isTauriRuntime() && <p data-testid="fleet-module-example">{t("orchestration.moduleActivationExample")}</p>}
          <p id={scope} data-testid="fleet-module-scope">
            {t(editorReviews ? "orchestration.moduleEditorReviewScope"
              : imageReview ? "orchestration.moduleReviewScope" : "orchestration.moduleActivationScope")}
          </p>
          <div className="flex flex-wrap items-end gap-2">
            <label className="grid min-w-0 gap-1">{t("orchestration.moduleActivationTarget")}
              <select ref={select} className="taomni-input" data-testid="fleet-module-target"
                value={module} disabled={busy || !!review} aria-describedby={scope} onChange={(e) => {
                  if (active.current) return;
                  const value = e.currentTarget.value;
                  selected.current = targetAllowed(value) && offered(value, editors) ? value : "";
                  setModule(selected.current);
                  reset(tracking === false ? "observer" : "ready");
                }}>
                <option value="">{t("orchestration.moduleActivationPick")}</option>
                {Object.entries(modulesForActivation).filter(([slug]) => offered(slug, editors)).map(([slug, m]) =>
                  <option key={slug} value={slug}>{m.name} {m.version}</option>)}
              </select>
            </label>
            <Button ref={check} busy={status === "checking"} data-testid="fleet-module-check"
              disabled={busy || !!review || !module || !tracking} onClick={() => void inspect("inspect")}>
              {t("orchestration.moduleActivationCheck")}
            </Button>
            <Button ref={prepare} busy={!disabling && status === "reviewing"} data-testid="fleet-module-review"
              disabled={status !== "disabled" || !tracking} onClick={() => void inspect("enable")}>
              {t("orchestration.moduleActivationReview")}
            </Button>
            {canDisable && <Button ref={prepareDisable} busy={disabling && status === "reviewing"}
              disabled={status !== "enabled" || !tracking} data-testid="fleet-module-disable-review"
              onClick={() => void inspect("disable")}>
              {t("orchestration.moduleDisableReview")}
            </Button>}
          </div>
          <p role="status" data-outcome={status} aria-live="polite" aria-atomic="true" data-testid="fleet-module-status">
            {t(statusLabel)}
          </p>
          {canDisable && target && <p id={scopeDisable} data-testid="fleet-module-disable-scope" className="break-words">
            {canReviewEditor ? t("orchestration.moduleEditorDisableScope", { name: target.name })
              : t("orchestration.moduleDisableScope")}
          </p>}
          {evidence && target && <div className="space-y-1 rounded border border-[var(--taomni-card-border)] p-2">
            <p className="break-all font-medium" data-testid="fleet-module-identity">
              {t("orchestration.moduleActivationIdentity", { id: evidence.moduleId, version: evidence.version })}
            </p>
            <p>{t("orchestration.moduleActivationDigest")}</p>
            <code className="block break-all" data-testid="fleet-module-digest">{evidence.archiveSha256}</code>
            <p id={consent} data-testid="fleet-module-permission">{t("orchestration.moduleActivationPermission")}</p>
            <p data-testid="fleet-module-detail">
              {t(disabling || status === "deactivated"
                ? module === "taoffice-pdf" ? "orchestration.modulePdfDisableEffect"
                  : canReviewEditor ? "orchestration.moduleEditorDisableEffect" : "orchestration.moduleDisableEffect"
                : module === "taoffice-visio" ? "orchestration.moduleActivationVisio"
                : module === "taoffice-word" ? "orchestration.moduleActivationWord"
                : module === "taoffice-ppt" ? "orchestration.moduleActivationPpt"
                : module === "taoffice-pdf" ? "orchestration.moduleActivationPdf" : "orchestration.moduleActivationImage")}
            </p>
          </div>}
          {review && target && <>
            <p data-testid="fleet-module-deadline">
              {t("orchestration.moduleActivationUntil", { time: new Date(review.expiresAtMs).toLocaleString(getLocale()) })}
            </p>
            {review.status !== "review" ? <>
              <label className="flex min-h-6 items-start gap-2">
                <input type="checkbox" className="taomni-checkbox" data-testid="fleet-module-disable-session"
                  checked={exclusive} disabled={busy} aria-describedby={scopeDisable}
                  onChange={(e) => setExclusive(e.currentTarget.checked)} />
                <span>{canReviewEditor ? t("orchestration.moduleEditorDisableSession", { name: target.name })
                  : t("orchestration.moduleDisableSession")}</span>
              </label>
              <label className="flex min-h-6 items-start gap-2">
                <input type="checkbox" className="taomni-checkbox" data-testid="fleet-module-disable-data"
                  checked={confirmed} disabled={busy} aria-describedby={consent}
                  onChange={(e) => setConfirmed(e.currentTarget.checked)} />
                <span>{t("orchestration.moduleDisableConsent", { name: target.name, version: target.version })}</span>
              </label>
            </> : <label className="flex min-h-6 items-start gap-2">
              <input type="checkbox" className="taomni-checkbox" data-testid="fleet-module-confirm" checked={confirmed}
                aria-describedby={consent} disabled={busy} onChange={(e) => setConfirmed(e.currentTarget.checked)} />
              <span>{t("orchestration.moduleActivationConsent", { name: target.name, version: target.version })}</span>
            </label>}
          </>}
          {(review || status === "reviewing" || status === "cancelling") && <div className="flex flex-wrap gap-2">
            <Button ref={cancel} busy={status === "cancelling"} disabled={status === "submitting"}
              data-testid="fleet-module-cancel" onClick={() => void withdraw()}>
              {t("orchestration.moduleActivationCancel")}
            </Button>
            {review && review.status !== "review" && <Button busy={status === "submitting"}
              disabled={busy || !confirmed || !exclusive} data-testid="fleet-module-disable"
              onClick={() => void submit(review.status)}>
              {t("orchestration.moduleDisableAllow")}
            </Button>}
            {review?.status === "review" && <Button busy={status === "submitting"} disabled={busy || !confirmed}
              data-testid="fleet-module-enable" onClick={() => void submit("review")}>
              {t("orchestration.moduleActivationAllow")}
            </Button>}
          </div>}
        </div>}
      </div>
    </section>
  );
}
