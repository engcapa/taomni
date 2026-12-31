import { useEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { sameSlotReview, type SlotReview } from "../../lib/orchestration/slotReview";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";

export function useSlotLimitEditor(limit: number, onSave: (value: number, original: SlotReview) => Promise<boolean>) {
  const t = useT();
  const connected = fleet((s) => s.connected);
  const main = fleet((s) => s.windowLabel === "main");
  const active = fleet((s) => s.activeSlots);
  const latest = fleet((s) => s.slotReview);
  const epoch = useVaultStore((s) => s.securityEpoch);
  const locked = useVaultStore((s) => s.transitionPending || s.requiresUnlock || s.state === "locked");
  const [original, setOriginal] = useState({ review: latest, epoch });
  const [draft, setDraft] = useState(String(limit));
  const [operation, setOperation] = useState<"saving" | "loading" | null>(null);
  const [clamped, setClamped] = useState(false);
  const [uncertain, setUncertain] = useState(false);
  const pending = useRef(false);
  const input = useRef<HTMLInputElement>(null);
  const reload = useRef<HTMLButtonElement>(null);
  const focus = useRef<"reload" | "input" | null>(null);
  const valid = /^(?:[1-9]|1[0-6])$/.test(draft);
  const slots = Number(draft);
  const stale = epoch !== original.epoch || !sameSlotReview(latest, original.review);
  const busy = operation !== null;
  const unavailable = !connected || !main || locked || !latest;
  const needsReload = unavailable || stale || uncertain;
  const canSave = !needsReload && valid && !busy;

  useEffect(() => {
    if (busy || !focus.current) return;
    const target = focus.current === "reload" ? reload.current : input.current;
    focus.current = null;
    target?.focus();
  }, [busy]);

  function checkBounds() {
    if (!/^-?[0-9]+$/.test(draft) || !Number.isFinite(slots) || (slots >= 1 && slots <= 16)) return;
    setDraft(String(Math.min(16, Math.max(1, slots))));
    setClamped(true);
  }

  async function save() {
    if (!canSave || !original.review || pending.current) return;
    pending.current = true;
    setOperation("saving");
    try {
      if (await onSave(slots, original.review)) return;
    } catch {
      // No native diagnostics are displayed in settings.
    } finally {
      pending.current = false;
      setOperation(null);
    }
    setUncertain(true);
    focus.current = "reload";
  }

  async function reloadLimit() {
    if (pending.current || !main || locked) return;
    pending.current = true;
    setOperation("loading");
    try {
      await fleet.getState().refresh();
      const current = fleet.getState();
      const vault = useVaultStore.getState();
      if (connectedToOriginal(current) && current.slotReview && vault.securityEpoch === epoch
        && !vault.transitionPending && !vault.requiresUnlock && vault.state !== "locked") {
        setOriginal({ review: current.slotReview, epoch });
        setDraft(String(current.slotReview.maxConcurrentSlots));
        setClamped(false);
        setUncertain(false);
        focus.current = "input";
        return;
      }
    } catch {
      // Keep the draft and the original pending review on refresh failure.
    } finally {
      pending.current = false;
      setOperation(null);
    }
    setUncertain(true);
    focus.current = "reload";
  }

  function connectedToOriginal(current: ReturnType<typeof fleet.getState>) {
    return current.connected && current.windowLabel === "main" && current.settingsOpen
      && (!original.review || original.review.generation === current.generation);
  }

  const measured = Number.isSafeInteger(active) && active >= 0 && connected;
  const editor = (
    <div>
      <label className="block mb-1 font-medium text-[var(--taomni-text)]" htmlFor="fleet-slots-input">
        {t("orchestration.settingsSlotsLabel")}
      </label>
      <input
        ref={input}
        id="fleet-slots-input"
        data-testid="fleet-settings-slots-input"
        type="number"
        min={1}
        max={16}
        step={1}
        aria-invalid={!valid}
        aria-describedby="fleet-slot-description"
        disabled={busy}
        value={draft}
        onChange={(event) => { setDraft(event.target.value); setClamped(false); }}
        onBlur={checkBounds}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229 || event.repeat
            || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey || event.key !== "Enter") return;
          event.preventDefault();
          if (valid) void save();
          else checkBounds();
        }}
        className="w-28 rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] aria-invalid:border-[var(--taomni-danger)] px-2 py-1.5 text-xs text-[var(--taomni-text)]"
      />
      <div id="fleet-slot-description" className="mt-1.5 space-y-1.5 text-[var(--taomni-text-muted)]">
        <p>{t("orchestration.settingsSlotsHint")}</p>
        {clamped && <p role="status" data-testid="fleet-slot-clamped">{t("orchestration.slotClamped", { slots })}</p>}
        {!valid && <p role="alert" className="text-[var(--taomni-danger-text)]">{t("orchestration.invalidSlots")}</p>}
        {valid && measured && !needsReload && (
          <p data-testid="fleet-slot-preview" role="status">
            {active >= slots
              ? t(active === slots ? "orchestration.slotDrainOne" : "orchestration.slotDrain",
                { active, slots, release: active - slots + 1 })
              : t("orchestration.slotSpace", { active, slots, free: slots - active })}
          </p>
        )}
        {operation !== "saving" && needsReload && (
          <div className="space-y-1.5">
            <p data-testid="fleet-slot-warning" role="alert">
              {t(unavailable ? "orchestration.slotUnavailable"
                : stale ? "orchestration.slotStale" : "orchestration.slotUnconfirmed")}
            </p>
            {main && !locked && (
              <Button ref={reload} busy={operation === "loading"} data-testid="fleet-slot-reload" onClick={() => void reloadLimit()}>
                {t("orchestration.slotReload")}
              </Button>
            )}
          </div>
        )}
        {operation === "loading" && <p role="status">{t("orchestration.slotLoading")}</p>}
      </div>
    </div>
  );
  return { busy, savingLimit: operation === "saving", canSave, editor, save };
}
