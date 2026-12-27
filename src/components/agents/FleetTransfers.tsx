import { useState } from "react";
import { useT } from "../../lib/i18n";
import { orchestrationRequest } from "../../lib/orchestration/ipc";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { Button } from "../ui/Button";

export function FleetTransfers() {
  const { runs, tasks, generation, connected, windowLabel, selectTask, refresh } = useOrchestrationStore();
  const t = useT();
  const [sending, setSending] = useState(false);
  const [error, setError] = useState(false);
  const run = runs.find((item) => item.mobileHandover?.state === "pending" && item.mobileHandover.direction !== "mobile");
  const offer = run?.mobileHandover;
  const task = tasks.find((row) => row.runId === run?.id);
  if (!offer || !run || windowLabel !== "main") return null;
  const decide = async (decision: "accepted" | "rejected") => {
    if (sending || !connected) return;
    setSending(true);
    setError(false);
    try {
      const res = await orchestrationRequest<{ id: string; state: string; runId: string }>("handover.decide", {
        id: offer.id, targetDir: offer.targetDir, runId: run.id, decision,
      });
      if (generation !== useOrchestrationStore.getState().generation) return;
      if (!res.ok || res.result?.id !== offer.id || res.result.runId !== run.id || res.result.state !== decision) {
        setError(true);
      } else if (decision === "accepted") {
        const current = useOrchestrationStore.getState();
        const currentRun = current.runs.find((row) => row.id === run.id);
        const currentTask = current.tasks.find((row) => row.id === task?.id && row.runId === run.id);
        if (currentRun?.mobileHandover?.id === offer.id && currentTask) selectTask(currentTask.id);
      }
      await refresh();
    } catch {
      setError(true);
    } finally {
      setSending(false);
    }
  };
  return <section data-testid="fleet-transfer" className="flex flex-wrap items-center gap-2 p-2 text-xs">
    <p className="min-w-0 flex-1 break-words">{t("orchestration.transfer")} · {run.objective} · {offer.targetDir}</p>
    <Button data-testid="fleet-transfer-accept" disabled={!connected || sending || !task}
      onClick={() => void decide("accepted")}>{t("orchestration.acceptTransfer")}</Button>
    <Button data-testid="fleet-transfer-reject" disabled={!connected || sending}
      onClick={() => void decide("rejected")}>{t("orchestration.rejectTransfer")}</Button>
    {error && <p role="alert">{t("orchestration.transferFailed")}</p>}
  </section>;
}
