import { useState } from "react";
import { useT } from "../../lib/i18n";
import type { IndexDetail } from "../../lib/orchestration/extendedIndex";

const roles = {
  ordinary: "orchestration.indexCompressedOrdinary",
  skipped: "orchestration.indexCompressedSkipped",
  intent: "orchestration.indexCompressedIntent",
  disk: "orchestration.indexCompressedDisk",
} as const satisfies Record<IndexDetail["role"], string>;
const states = {
  unchanged: "orchestration.indexCompressedSame",
  contentOnly: "orchestration.indexCompressedContent",
  modeOnly: "orchestration.indexCompressedMode",
  contentAndMode: "orchestration.indexCompressedBoth",
  indexOnly: "orchestration.indexCompressedOnly",
  present: "orchestration.indexCompressedPresent",
  missing: "orchestration.indexCompressedMissing",
  diskOnly: "orchestration.indexCompressedOutside",
} as const satisfies Record<IndexDetail["state"], string>;

const pageSize = 6;

// Pages switch only between rows of this already verified response.
// No additional read, approval or file lookup is attached to navigation.
export function FleetCompressedEntries({ entries, disabled, onRangeChange }: {
  entries: IndexDetail[];
  disabled: boolean;
  onRangeChange: () => void;
}) {
  const t = useT();
  const [start, setStart] = useState(-1);
  const steps = Array.from({ length: Math.ceil(entries.length / pageSize) }, (_, i) => i * pageSize);
  const visible = start < 0 ? entries : entries.slice(start, start + pageSize);

  return <section data-testid="fleet-index-v4-details" className="space-y-2">
    <h4 className="font-semibold">{t("orchestration.indexCompressedDetails", { count: entries.length })}</h4>
    <p>{t("orchestration.indexCompressedOrder")}</p>
    {steps.length > 1 && <label className="block">
      {t("orchestration.indexCompressedPage")}
      <select data-testid="fleet-index-v4-range" className="taomni-input w-full" value={start} disabled={disabled}
        onChange={(event) => {
          const offset = Number(event.target.value);
          if (offset === -1 || steps.includes(offset)) {
            onRangeChange();
            setStart(offset);
          }
        }}>
        <option value={-1}>{t("orchestration.indexCompressedAll")}</option>
        {steps.map((n) => <option key={n} value={n}>
          {t("orchestration.indexCompressedRange", { first: n + 1, last: Math.min(n + pageSize, entries.length) })}
        </option>)}
      </select>
    </label>}
    <ol data-testid="fleet-index-v4-items" aria-live="polite" className="max-h-48 space-y-1 overflow-y-auto">
      {visible.map((row) => <li key={row.position} value={row.position}>
        {t("orchestration.indexCompressedRow", {
          position: row.position, role: t(roles[row.role]), state: t(states[row.state]),
        })}
      </li>)}
    </ol>
  </section>;
}
