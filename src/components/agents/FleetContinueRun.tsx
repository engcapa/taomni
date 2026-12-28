import { useState } from "react";
import { useT } from "../../lib/i18n";
import type { OrchestrationRun } from "../../lib/orchestration/ipc";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { Button } from "../ui/Button";
import { FleetNewRunModal } from "./FleetNewRunModal";

export function FleetContinueRun({ source }: { source: OrchestrationRun }) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const generation = useOrchestrationStore((s) => s.generation);
  const canPlan = useOrchestrationStore((s) => s.capabilities.includes("run.plan"));
  if (!canPlan) return null;
  return <>
    <Button data-testid="fleet-continue-frozen" onClick={() => setOpen(true)}>
      {t("orchestration.continueFrozen")}
    </Button>
    {open && <FleetNewRunModal restoredObjective={source.objective} onClose={() => setOpen(false)}
      onSubmit={async (input) => {
        const current = useOrchestrationStore.getState();
        if (current.generation !== generation || !current.runs.some((r) =>
          r.id === source.id && r.state === "frozen" && r.createdAtMs === source.createdAtMs)) return false;
        const ok = await current.createRunWithTasks({ ...input,
          continuationOf: { runId: source.id, createdAtMs: source.createdAtMs, generation } });
        if (ok) setOpen(false);
        return ok;
      }} />}
  </>;
}
