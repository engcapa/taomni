import { useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { orchestrationRequest } from "../../lib/orchestration/ipc";
import { omittedBatches, omittedRequest, readOmittedCount } from "../../lib/orchestration/omittedHandoff";
import type { PortablePreview } from "../../lib/orchestration/portableHandoff";
import { ThemedSelect } from "../ThemedSelect";
import { Button } from "../ui/Button";
import { useObservedOwner } from "./useObservedOwner";

type Props = { preview: PortablePreview; current: () => boolean };

export function FleetOmittedHandoff({ preview, current }: Props) {
  const owner = useObservedOwner(preview.handoffId, (state) => {
    if (!state.capabilities.includes("handoff.omitted") || state.settingsOpen || state.newRunOpen ||
      !state.subscriptionId || !current() || Date.now() >= preview.expiresAtMs) return null;
    return JSON.stringify([state.generation, state.subscriptionId, state.compactDetail]);
  });
  if (!owner.binding) return null;
  const batches = omittedBatches(preview);
  if (!batches.length) return null;
  // Re-reading is allowed on a fresh matching subscription. Neither a
  // selection nor a result follows the subscription across that boundary.
  return <BatchReader key={owner.binding} preview={preview} current={owner.current}
    positions={batches.map((item) => item.itemId.slice("recent".length))} />;
}

function BatchReader({ preview, current, positions }: Props & { positions: string[] }) {
  const t = useT();
  const [position, pick] = useState(positions[0]);
  const [status, setStatus] = useState<"reading" | "unknown" | number | null>(null);
  const flight = useRef<string | null>(null);
  useLayoutEffect(() => () => { flight.current = null; }, []);

  function select(next: string) {
    if (!current() || next === position || !positions.includes(next)) return;
    flight.current = null;
    setStatus(null);
    pick(next);
  }

  async function inspect() {
    if (flight.current || !current()) return;
    if (typeof status === "number") {
      setStatus(null);
      return;
    }
    const itemId = "recent" + position;
    const params = omittedRequest(preview, itemId, Date.now());
    if (!params) return;
    const id = crypto.randomUUID();
    flight.current = id;
    setStatus("reading");
    let count: number | null = null;
    try {
      const response = await orchestrationRequest<unknown>("handoff.omitted", params, id);
      if (flight.current !== id || !current()) return;
      count = readOmittedCount(response, id, preview, itemId, Date.now());
    } catch {
      // The transport error and the original data never reach the view.
    }
    if (flight.current !== id || !current()) return;
    flight.current = null;
    setStatus(count ?? "unknown");
  }

  const label = t("orchestration.omittedBatch");
  const options = positions.map((value) => ({ value, label: t("orchestration.omittedPosition", { position: value }) }));
  return <fieldset data-testid="fleet-handoff-omitted"
    className="min-w-0 space-y-2 rounded border border-[var(--taomni-card-border)] p-2">
    <legend className="px-1 font-medium">{t("orchestration.omittedHeading")}</legend>
    <p className="text-[var(--taomni-text-muted)]">{t("orchestration.omittedHelp")}</p>
    <div className="flex flex-wrap items-center gap-2">
      {options.length > 12
        ? <ThemedSelect label={label} testId="fleet-handoff-omitted-batch" className="min-w-0 flex-1"
          options={options} value={position} onChange={select} />
        : <select aria-label={label} data-testid="fleet-handoff-omitted-batch" className="taomni-input min-w-0 flex-1"
          value={position} onChange={(event) => select(event.target.value)}>
          {options.map((option) => <option key={option.value} value={option.value}>{option.label}</option>)}
        </select>}
      <Button data-testid="fleet-handoff-omitted-check" aria-disabled={status === "reading" || undefined}
        onKeyDown={(event) => {
          if ((event.repeat || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) &&
            (event.key === "Enter" || event.key === " ")) event.preventDefault();
        }}
        onClick={() => void inspect()}>
        {t(typeof status === "number" ? "orchestration.omittedHide" : "orchestration.omittedCheck")}
      </Button>
    </div>
    {status === "reading" && <p role="status">{t("orchestration.omittedPending")}</p>}
    {status === "unknown" && <p role="alert" data-testid="fleet-handoff-omitted-error">
      {t("orchestration.omittedError")}
    </p>}
    {typeof status === "number" && <p role="status" data-testid="fleet-handoff-omitted-result">
      {t("orchestration.portableCount", { position, count: status })}
    </p>}
  </fieldset>;
}
