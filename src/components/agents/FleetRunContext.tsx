import { useState } from "react";
import { useT } from "../../lib/i18n";
import { orchestrationRequest } from "../../lib/orchestration/ipc";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { usageTokens } from "./usageTokens";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";
import { FleetTaskFlow } from "./FleetTaskFlow";

export function FleetRunContext() {
  const t = useT();
  const { runs, tasks, selectedTaskId, refresh, capabilities, connected, windowLabel, setPage } = useOrchestrationStore();
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const current = tasks.find((task) => task.id === selectedTaskId);
  const run = runs.find((r) => r.id === current?.runId);
  if (!run || !current) return null;
  const group = tasks.filter((row) => row.runId === run.id);
  const completed = group.filter((row) => row.state === "completed").length;
  const recorded = group.flatMap((row) => row.usage ? [usageTokens(row.usage)] : []);
  const tokens = recorded.reduce((sum, value) => sum + value, 0).toLocaleString();
  const usage = !recorded.length ? t("orchestration.noUsage")
    : group.some((row) => row.attemptCount > 0 && !row.usage) ? t("orchestration.usagePartial", { tokens }) : tokens;
  const local = capabilities.includes("local.inspect") && run.leadAgent === "Taomni Built-in";
  const start = async () => {
    if (!connected || busy || !local) return;
    const generation = useOrchestrationStore.getState().generation;
    setBusy(true);
    try {
      const result = await orchestrationRequest("local.inspect", { runId: run.id });
      if (useOrchestrationStore.getState().generation !== generation) return;
      if (!result.ok) {
        await refresh();
        if (useOrchestrationStore.getState().generation !== generation) return;
        const key = result.error?.messageKey;
        useOrchestrationStore.setState({ error: key === "orch.error.commitChanged" || key === "orch.error.invalidRun"
          ? t("orchestration.baseChanged") : key ?? t("orchestration.gitUnavailable") });
      } else await refresh();
    } finally {
      setBusy(false);
    }
  };
  const dependencies = group.filter((task) => current.dependsOn?.includes(task.id));
  const panel = (
    <div className="space-y-4 break-words text-xs text-[var(--taomni-text)]">
      <h3 className="text-sm font-semibold">{run.objective}</h3>
      <p>{run.projectId}</p>
      <div>
        <div className="flex justify-between gap-2">
          <span>{t("orchestration.progress")}</span>
          <span className="font-mono">{completed} / {group.length}</span>
        </div>
        <progress className="mt-2 w-full accent-[var(--taomni-accent)]" value={completed} max={group.length} />
      </div>
      <FleetTaskFlow task={current} run={run} />
      <ol className="space-y-1">
        {group.map((row) => (
          <li key={row.id}>
            <button type="button" data-testid={`fleet-context-task-${row.id}`}
              aria-current={row.id === current.id || undefined}
              className="flex w-full items-baseline gap-2 rounded px-2 py-1.5 text-left hover:bg-[var(--taomni-hover)] aria-[current=true]:bg-[var(--taomni-selected)] aria-[current=true]:text-[var(--taomni-accent)]"
              onClick={() => { useOrchestrationStore.getState().selectTask(row.id); setOpen(false); }}>
              <span aria-hidden="true">{row.state === "completed" ? "✓" : row.state === "failed" ? "!" : "○"}</span>
              <span className="line-clamp-2" title={row.title}>{row.title}</span>
            </button>
          </li>
        ))}
      </ol>
      {dependencies.length > 0 && <div data-testid="fleet-dependencies">
        <h4 className="font-semibold">{t("orchestration.depends")}</h4>
        {dependencies.map((row) => <p key={row.id}>{row.title}</p>)}
      </div>}
      {current.baseCommit && (
        <div className="space-y-1">
          <h4 className="font-semibold">{t("orchestration.pinnedCommit")}</h4>
          <p data-testid="fleet-pinned-commit" className="break-all font-mono">{current.baseCommit}</p>
        </div>
      )}
      <dl className="space-y-2 border-t border-[var(--taomni-card-border)] pt-3">
        {[
          [t("orchestration.mode"), run.policyVersion],
          [t("orchestration.environment"), t("orchestration.local")],
          [t("orchestration.newRunBaseRef"), run.baseRef],
          [t("orchestration.newRunLeadAgent"), run.leadAgent],
          [t("orchestration.scope"), current.requestedScope?.join(", ") || "—"],
          [t("orchestration.usageTab"), usage],
        ].map(([label, value]) => (
          <div key={label}>
            <dt className="text-ui-small text-[var(--taomni-text-muted)]">{label}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
      {current.attemptCount === 0 && <p>{t(local ? "orchestration.limited" : "orchestration.planned")}</p>}
      <Button variant="link" data-testid="fleet-context-usage" onClick={() => { setOpen(false); setPage("usage"); }}>
        {t("orchestration.usageDetail")}
      </Button>
    </div>
  );
  return <>
    <div className="absolute bottom-2 left-3">
      {local && group.some((row) => row.state === "ready") && (
        <Button data-testid="fleet-local-inspect" busy={busy} disabled={!connected || windowLabel !== "main"} onClick={() => void start()}>
          {t("orchestration.localStart")}
        </Button>
      )}
    </div>
    <aside data-testid="fleet-run-context" className="hidden w-[clamp(200px,20vw,320px)] shrink-0 overflow-auto border-l border-[var(--taomni-card-border)] bg-[var(--taomni-panel-bg)] p-4 min-[1151px]:block">
      {panel}
    </aside>
    <div className="absolute right-3 bottom-2 min-[1151px]:hidden">
      <Button data-testid="fleet-run-details" onClick={() => setOpen(true)}>{t("orchestration.runDetails")}</Button>
    </div>
    {open && (
      <Modal title={t("orchestration.runDetails")} testId="fleet-run-modal"
        initialFocus='[data-testid="fleet-run-close"]'
        footer={<Button data-testid="fleet-run-close" onClick={() => setOpen(false)}>{t("orchestration.settingsClose")}</Button>}
        onCancel={() => setOpen(false)} closeLabel={t("orchestration.settingsClose")}>
        {panel}
      </Modal>
    )}
  </>;
}
