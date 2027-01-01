import { useId, useState } from "react";
import { useT } from "../../lib/i18n";
import type { PortablePreview } from "../../lib/orchestration/portableHandoff";
import type { PortableDraft } from "./useTaskHandoff";

type ChoiceProps = {
  draft: PortableDraft | null;
  change: (value: PortableDraft | null) => void;
  review: () => Promise<void>;
  disabled: boolean;
};

export function PortableChoices({ draft, change, review, disabled }: ChoiceProps) {
  const t = useT();
  const hint = useId();
  const [adjusted, setAdjusted] = useState(false);
  const valid = !!draft && /^[0-9]{4,5}$/.test(draft.budget) &&
    Number(draft.budget) >= 1000 && Number(draft.budget) <= 64000;
  return <fieldset className="space-y-2" disabled={disabled}>
    <label className="flex min-h-6 items-center gap-2">
      <input type="checkbox" className="taomni-checkbox" data-testid="fleet-handoff-portable"
        checked={!!draft} onChange={(event) => {
          setAdjusted(false);
          change(event.target.checked ? { budget: "16000", includeSummary: false, includeRecent: false } : null);
        }} />
      {t("orchestration.portableOptIn")}
    </label>
    <p className="text-[var(--taomni-text-muted)]">{t("orchestration.portableEligibility")}</p>
    {draft && <>
      <p>{t("orchestration.portableBase")}</p>
      <label className="flex flex-wrap items-center gap-2">
        {t("orchestration.portableBudget")}
        <input type="number" inputMode="numeric" autoComplete="off" min={1000} max={64000} step={1}
          data-testid="fleet-handoff-budget" className="taomni-input w-28 px-2 py-1" value={draft.budget}
          aria-describedby={hint} aria-invalid={!valid}
          onChange={(event) => {
            setAdjusted(false);
            change({ ...draft, budget: event.target.value });
          }}
          onBlur={() => {
            if (valid || disabled || !/^-?\d+$/.test(draft.budget)) return;
            const budget = String(Math.min(64000, Math.max(1000, Number(draft.budget))));
            change({ ...draft, budget });
            setAdjusted(true);
          }}
          onKeyDown={(event) => {
            if (event.key !== "Enter" || event.repeat || event.nativeEvent.isComposing ||
              event.nativeEvent.keyCode === 229 || event.defaultPrevented) return;
            event.preventDefault();
            event.stopPropagation();
            if (valid) void review();
          }} />
      </label>
      <div id={hint} className="space-y-1">
        {!valid && <p role="alert" className="text-[var(--taomni-danger-text)]">{t("orchestration.portableInvalid")}</p>}
        {adjusted && valid && <p role="status">{t("orchestration.portableAdjusted", { budget: draft.budget })}</p>}
        <p className="text-[var(--taomni-text-muted)]">{t("orchestration.portableRule")}</p>
      </div>
      <label className="flex min-h-6 items-center gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="fleet-handoff-summary"
          checked={draft.includeSummary} onChange={(e) => change({ ...draft, includeSummary: e.target.checked })} />
        {t("orchestration.portableSummary")}
      </label>
      <label className="flex min-h-6 items-center gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="fleet-handoff-recent"
          checked={draft.includeRecent} onChange={(e) => change({ ...draft, includeRecent: e.target.checked })} />
        {t("orchestration.portableRecent")}
      </label>
      <p>{t("orchestration.portableBoundary")}</p>
    </>}
  </fieldset>;
}

export function PortableDetails({ preview, title }: { preview: PortablePreview; title: string }) {
  const t = useT();
  const { includeSummary, includeRecent } = preview.selection.portable;
  const recent = preview.selectedItems.slice(includeSummary ? 3 : 2);
  return <>
    <p className="font-medium">{t("orchestration.portableRoute", { title })}</p>
    <p>{t(preview.selectedItems[1].content === "planChangeApproved" ?
      "orchestration.portableChange" : "orchestration.portableRead")}</p>
    {includeSummary && <p>{t("orchestration.portablePreserved")}</p>}
    {includeRecent && <div className="space-y-1">
      <p data-testid="fleet-handoff-portable-counts">{t("orchestration.portableCounts", {
        included: recent.length, omitted: preview.omittedRanges.length, earlier: preview.earlier,
      })}</p>
      {recent.length > 0 && <ol className="grid grid-cols-[repeat(auto-fit,minmax(min(100%,11rem),1fr))] gap-x-3 gap-y-1">
        {recent.map((item, index) => <li key={item.itemId}>{t("orchestration.portableCount", {
          position: index + 1, count: Number(item.content.slice("reviewSent:".length)),
        })}</li>)}
      </ol>}
    </div>}
    <p>{t("orchestration.portableSize", { bytes: preview.totalBytes, budget: preview.budgetBytes })}</p>
    <p className="text-[var(--taomni-text-muted)]">{t("orchestration.portableRule")}</p>
    <p>{t("orchestration.portableBoundary")}</p>
  </>;
}
