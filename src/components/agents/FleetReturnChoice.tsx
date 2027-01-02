import { useT } from "../../lib/i18n";
import { maxReviewPeriods, type ReturnInterval } from "../../lib/orchestration/returnPeriods";

type Kind = "unused" | "inactive" | "group";
export type ReturnChoice = { readmit?: Kind; interval: ReturnInterval; depth: string };

export const noReturn: ReturnChoice = { interval: "strict", depth: "" };

type Props = {
  choice: ReturnChoice;
  change: (next: ReturnChoice) => void;
  active: number;
  mayReadmit: boolean;
  validDepth: boolean;
};

// Keep the chosen operation and its depth together. Changing the cohort or
// switching away from a mode must also forget its earlier interval.
export function FleetReturnChoice({ choice, change, active, mayReadmit, validDepth }: Props) {
  const t = useT();
  const { readmit, interval, depth } = choice;
  const absent = interval === "absent";
  const single = interval === "singleGap";
  const remaining = interval === "remaining";
  const staggered = interval === "staggered";
  const replacement = interval === "replacementGap";
  const jointReplacement = interval === "replacementRemaining";
  const independent = absent || single || remaining || staggered || active === 6;
  const retained = interval === "retained";
  const rejoined = interval === "rejoined";
  const repeated = interval === "repeated";
  const maxReductions = interval !== "strict" ? maxReviewPeriods : 7 - active;

  function toggle(enabled: boolean, kind: Kind, next: ReturnInterval = "strict") {
    change(enabled ? { readmit: kind, interval: next, depth: "" } : noReturn);
  }

  return <>
    <label className="flex min-h-6 items-start gap-2">
      <input type="checkbox" className="taomni-checkbox" data-testid="fleet-limited-readmit"
        disabled={!!readmit && readmit !== "unused"} checked={readmit === "unused"}
        onChange={(e) => toggle(e.target.checked, "unused")} />
      <span>{t(mayReadmit ? "orchestration.limitedReadmit" : "orchestration.limitedReplacementUnused")}</span>
    </label>
    <label className="flex min-h-6 items-start gap-2">
      <input type="checkbox" className="taomni-checkbox" data-testid="fleet-limited-readmit-paid"
        disabled={!!readmit && readmit !== "inactive"} checked={readmit === "inactive"}
        onChange={(e) => toggle(e.target.checked, "inactive")} />
      <span>{t(mayReadmit ? "orchestration.limitedReadmitPaid" : "orchestration.limitedReplacementPaid")}</span>
    </label>
    {!mayReadmit && (readmit === "unused" || readmit === "inactive") && <>
      <label className="flex min-h-6 items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="fleet-return-replacement-gap"
          disabled={jointReplacement} checked={replacement}
          onChange={(e) => toggle(true, readmit, e.target.checked ? "replacementGap" : "strict")} />
        <span>{t("orchestration.limitedReplacementGap")}</span>
      </label>
      <label className="flex min-h-6 items-start gap-2">
        <input type="checkbox" className="taomni-checkbox" data-testid="fleet-return-replacement-remaining"
          disabled={replacement} checked={jointReplacement}
          onChange={(e) => toggle(true, readmit, e.target.checked ? "replacementRemaining" : "strict")} />
        <span>{t("orchestration.limitedReplacementRemaining")}</span>
      </label>
    </>}
    {mayReadmit && active <= 5 && <label className="flex min-h-6 items-start gap-2">
      <input type="checkbox" className="taomni-checkbox" data-testid="fleet-limited-readmit-group"
        disabled={!!readmit && (readmit !== "group" || independent)} checked={readmit === "group" && !independent}
        onChange={(e) => toggle(e.target.checked, "group")} />
      <span>{t("orchestration.limitedReadmitGroup")}</span>
    </label>}
    {mayReadmit && <label className="flex min-h-6 items-start gap-2">
      <input type="checkbox" className="taomni-checkbox" data-testid="fleet-return-single-gap"
        disabled={!!readmit && !single} checked={single}
        onChange={(e) => toggle(e.target.checked, "group", "singleGap")} />
      <span>{t("orchestration.limitedSingleGapChoice")}</span>
    </label>}
    {mayReadmit && active >= 2 && <label className="flex min-h-6 items-start gap-2">
      <input type="checkbox" className="taomni-checkbox" data-testid="fleet-return-remaining"
        disabled={!!readmit && !remaining} checked={remaining}
        onChange={(e) => toggle(e.target.checked, "group", "remaining")} />
      <span>{t("orchestration.limitedRemainingChoice")}</span>
    </label>}
    {mayReadmit && active >= 2 && <label className="flex min-h-6 items-start gap-2">
      <input type="checkbox" className="taomni-checkbox" data-testid="fleet-return-staggered"
        disabled={!!readmit && !staggered} checked={staggered}
        onChange={(e) => toggle(e.target.checked, "group", "staggered")} />
      <span>{t("orchestration.limitedStaggeredChoice")}</span>
    </label>}
    {mayReadmit && <label className="flex min-h-6 items-start gap-2">
      <input type="checkbox" className="taomni-checkbox" data-testid="fleet-return-absent"
        disabled={!!readmit && !absent} checked={absent}
        onChange={(e) => toggle(e.target.checked, "group", "absent")} />
      <span>{t("orchestration.limitedAbsentChoice")}</span>
    </label>}
    {readmit === "group" && !independent && <label className="flex min-h-6 items-start gap-2">
      <input type="checkbox" className="taomni-checkbox" data-testid="fleet-return-retained" checked={retained}
        onChange={(e) => toggle(true, "group", e.target.checked ? "retained" : "strict")} />
      <span>{t("orchestration.limitedPeriodChoice")}</span>
    </label>}
    {readmit === "group" && !independent && active > 1 && <label className="flex min-h-6 items-start gap-2">
      <input type="checkbox" className="taomni-checkbox" data-testid="fleet-return-rejoined" checked={rejoined}
        onChange={(e) => toggle(true, "group", e.target.checked ? "rejoined" : "strict")} />
      <span>{t("orchestration.limitedRejoinedChoice")}</span>
    </label>}
    {mayReadmit && (active === 6 || (readmit === "group" && !independent && active > 1)) && <label className="flex min-h-6 items-start gap-2">
      <input type="checkbox" className="taomni-checkbox" data-testid="fleet-return-repeated" checked={repeated}
        disabled={active === 6 && !!readmit && !repeated}
        onChange={(e) => toggle(active !== 6 || e.target.checked, "group", e.target.checked ? "repeated" : "strict")} />
      <span>{t("orchestration.limitedRepeatedChoice")}</span>
    </label>}
    {(readmit === "group" || replacement || jointReplacement) && <label className="block">
      {t(single || replacement ? "orchestration.limitedSingleGapDepth"
        : remaining || jointReplacement ? "orchestration.limitedRemainingDepth" : staggered ? "orchestration.limitedStaggeredDepth"
        : absent ? "orchestration.limitedAbsentDepth" : repeated ? "orchestration.limitedRepeatedDepth"
        : rejoined ? "orchestration.limitedRejoinedDepth" : retained ? "orchestration.limitedPeriodDepth"
        : "orchestration.limitedReductionDepth", { max: maxReductions })}
      <input data-testid="fleet-return-depth" inputMode="numeric" className="taomni-input w-full"
        autoComplete="off" spellCheck={false} aria-invalid={!validDepth} value={depth} onChange={(e) => change({ ...choice, depth: e.target.value })} />
      {!validDepth && <span role="alert">{t(absent || staggered ? "orchestration.limitedAbsentInvalid"
        : repeated ? "orchestration.limitedRepeatedInvalid" : interval !== "strict" ? "orchestration.limitedPeriodInvalid"
        : "orchestration.limitedReductionInvalid", { max: maxReductions })}</span>}
    </label>}
  </>;
}
