import { useId, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { localReset } from "./budgetPeriod";
import { useDeadline } from "./FleetApproval";

// The manual budget controls may include seconds and milliseconds. Check the
// wall minute with the same gap/fold rules as independent funding, then keep
// the exact sub-minute value accepted by the native datetime-local field.
function localInstant(text: string) {
  const parts = /^(\d{4}-\d\d-\d\dT\d\d:\d\d)(?::([0-5]\d)(?:\.(\d{1,3}))?)?$/.exec(text);
  if (!parts) return NaN;
  const minute = localReset(parts[1]);
  const extra = Number(parts[2] ?? 0) * 1000 + Number((parts[3] ?? "").padEnd(3, "0"));
  return Date.parse(text) === minute + extra ? minute + extra : NaN;
}

export function validBudgetEnd(at: number) {
  return Number.isSafeInteger(at) && at > Date.now() && at <= 8_640_000_000_000_000;
}

const empty = { text: "", instant: NaN, retired: false, incomplete: false };
type Draft = typeof empty;

function changed(draft: Draft) {
  return Number.isFinite(draft.instant)
    && (!validBudgetEnd(draft.instant) || localInstant(draft.text) !== draft.instant);
}

export function useManualBudgetEnd(previous: number | null | undefined, onEdit: () => void) {
  const [draft, setDraft] = useState(empty);
  const input = useRef<HTMLInputElement>(null);
  const expired = useDeadline(previous);
  const fixed = typeof previous === "number" && !expired;
  const entered = !!draft.text || draft.incomplete;
  const elapsed = useDeadline(Number.isFinite(draft.instant) && !draft.retired ? draft.instant : undefined);
  const stale = draft.retired || elapsed || changed(draft);

  // A clock rollback or return to the old zone must not revive approval.
  // The user may still enter a different time or clear an optional field.
  useLayoutEffect(() => {
    if (!entered || draft.retired) return;
    const recheck = () => {
      if (changed(draft)) setDraft((value) => value === draft ? { ...draft, retired: true } : value);
    };
    if (stale) recheck();
    window.addEventListener("focus", recheck);
    document.addEventListener("visibilitychange", recheck);
    return () => {
      window.removeEventListener("focus", recheck);
      document.removeEventListener("visibilitychange", recheck);
    };
  }, [draft, entered, stale]);

  function edit(field: HTMLInputElement) {
    const text = field.value;
    setDraft({ text, instant: localInstant(text), retired: false, incomplete: field.validity.badInput });
    onEdit();
  }

  function current(signedEnd?: number) {
    // An independently verified instant never needs local reinterpretation.
    if (signedEnd !== undefined) return validBudgetEnd(signedEnd);
    if (fixed) {
      if (validBudgetEnd(previous)) return true;
      setDraft({ ...empty });
      return false;
    }
    if (input.current?.validity.badInput) {
      edit(input.current);
      return false;
    }
    if (!entered) return true;
    if (draft.incomplete || !Number.isFinite(draft.instant)) return false;
    if (!stale && !changed(draft)) return true;
    setDraft({ ...draft, retired: true });
    return false;
  }

  return {
    text: draft.text, input, fixed, expired, entered, current, edit, stale, incomplete: draft.incomplete,
    clear: () => setDraft(empty),
    end: stale || draft.incomplete ? NaN : draft.instant,
    fixedAt: fixed ? previous : undefined,
  };
}

export function FleetManualBudgetEnd({ manual, suppressed, ...props }: {
  manual: ReturnType<typeof useManualBudgetEnd>; suppressed: boolean; "data-testid": string;
}) {
  const t = useT();
  const id = useId();
  const disabled = manual.fixed || suppressed;
  const error = !disabled && manual.entered && !Number.isFinite(manual.end);
  const message = suppressed ? "" : manual.fixedAt !== undefined
    ? t("orchestration.periodCurrentUTC", { time: new Date(manual.fixedAt).toISOString() })
    : !manual.entered ? "" : manual.incomplete ? t("orchestration.budgetRenewalDateRequired")
    : manual.stale ? t("orchestration.periodLocalChanged")
    : error ? t("orchestration.periodLocalAmbiguous")
    : t("orchestration.periodSelectedUTC", { time: new Date(manual.end).toISOString() });
  return <>
    <label className="block">{t("orchestration.budgetPeriodEnd")}
      <input type="datetime-local" className="taomni-input w-full" {...props} ref={manual.input}
        disabled={disabled} value={disabled ? "" : manual.text}
        aria-invalid={error || undefined} aria-describedby={message ? id : undefined}
        onChange={(e) => manual.edit(e.currentTarget)}
        onBlur={(e) => {
          if (disabled) return;
          if (manual.incomplete && !e.currentTarget.validity.badInput) manual.edit(e.currentTarget);
          else manual.current();
        }} />
    </label>
    {message && <p id={id} role="status" className="break-words">{message}</p>}
  </>;
}
