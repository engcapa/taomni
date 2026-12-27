import { useEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { orchestrationRequest, type OrchestrationFileStatProjection, type OrchestrationRun, type OrchestrationTask } from "../../lib/orchestration/ipc";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";

function safePath(path: string) {
  return new TextEncoder().encode(path).length <= 1024 && !/[\\:\p{Cc}]/u.test(path) &&
    path.split("/").every((part) => part.length > 0 && !part.startsWith(".") && !/[. ]$/.test(part));
}

function hasScopes(task?: OrchestrationTask) {
  return !!task?.requestedScope?.includes("fs.stat") && task.requestedScope.includes("worktree:read");
}

function validProjection(data: OrchestrationFileStatProjection) {
  return data.action === "fs.stat" && data.kind === "regular-file" &&
    typeof data.sizeBytes === "string" && /^(0|[1-9]\d{0,18})$/.test(data.sizeBytes) &&
    BigInt(data.sizeBytes) <= 9223372036854775807n &&
    typeof data.modifiedAtUnixMs === "string" && /^(0|-?[1-9]\d{0,21})$/.test(data.modifiedAtUnixMs);
}

export function FleetFileStat({ run, task }: { run: OrchestrationRun; task: OrchestrationTask }) {
  const t = useT();
  const { generation, connected, windowLabel } = useOrchestrationStore();
  const [path, setPath] = useState("");
  const vaultEpoch = useVaultStore((s) => s.securityEpoch);
  const vaultBlocked = useVaultStore((s) => s.state === "locked" || s.transitionPending || s.requiresUnlock);
  const [receipt, setResult] = useState<{ projection: OrchestrationFileStatProjection; vaultEpoch: number }>();
  const result = receipt?.vaultEpoch === vaultEpoch && !vaultBlocked ? receipt.projection : undefined;
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const mounted = useRef(true);
  const request = useRef(0);
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; request.current += 1; };
  }, []);
  useEffect(() => { request.current += 1; setResult(undefined); setError(""); setBusy(false); }, [vaultEpoch, vaultBlocked]);
  const valid = connected && windowLabel === "main" && run.state === "active" && task.dispatchState === "active" &&
    !!task.activeDispatchId && hasScopes(task);
  const ownsSelection = () => {
    const current = useOrchestrationStore.getState();
    const selected = current.tasks.find((row) => row.id === task.id);
    const vault = useVaultStore.getState();
    return vault.securityEpoch === vaultEpoch && vault.state !== "locked" && !vault.transitionPending && !vault.requiresUnlock &&
      mounted.current && current.connected && current.windowLabel === "main" &&
      current.generation === generation && current.runs.some((r) => r.id === run.id && r.state === "active") &&
      selected?.runId === run.id && selected.dispatchState === "active" &&
      selected.activeDispatchId === task.activeDispatchId && hasScopes(selected);
  };
  const read = async () => {
    if (busy || vaultBlocked || !valid || !safePath(path) || !ownsSelection()) return;
    const attempt = ++request.current;
    const current = () => request.current === attempt && ownsSelection();
    setBusy(true); setResult(undefined); setError("");
    try {
      const response = await orchestrationRequest<OrchestrationFileStatProjection>("domain.execute", {
        action: "fs.stat", runId: run.id, taskId: task.id, dispatchId: task.activeDispatchId, path,
      });
      if (!current()) return;
      const data = response.result;
      if (!response.ok || !data) {
        const key = response.error?.messageKey;
        setError(key === "orch.error.fileStatChanged" ? t("orchestration.fileStatChanged")
          : key === "orch.error.fileStatUnsupported" ? t("orchestration.fileStatUnsupported")
          : key === "orch.error.previewOnly" ? key : t("orchestration.fileStatDenied"));
        return;
      }
      if (!validProjection(data) || data.runId !== run.id || data.taskId !== task.id || data.dispatchId !== task.activeDispatchId) {
        setError(t("orchestration.fileStatDenied")); return;
      }
      setResult({ projection: data, vaultEpoch });
    } catch {
      if (current()) setError(t("orchestration.fileStatDenied"));
    } finally {
      if (mounted.current && request.current === attempt) setBusy(false);
    }
  };
  if (!valid) return null;
  const pathValid = safePath(path);
  const modified = result && Number(result.modifiedAtUnixMs);
  const date = modified != null && Math.abs(modified) <= 8.64e15 ? new Date(modified).toLocaleString() : undefined;
  return <div className="space-y-2 rounded border border-[var(--taomni-card-border)] p-2">
    <label className="block" htmlFor="fleet-file-stat-path">{t("orchestration.fileStatPath")}</label>
    <input id="fleet-file-stat-path" data-testid="fleet-file-stat-path" className="taomni-input w-full"
      value={path} disabled={busy || vaultBlocked} placeholder="docs/report.md" autoComplete="off" spellCheck={false}
      aria-invalid={Boolean(path) && !pathValid} aria-describedby="fleet-file-stat-path-help"
      onChange={(e) => {
        setPath(e.target.value); setResult(undefined); setError("");
      }} onKeyDown={(e) => {
        if (e.key !== "Enter" || e.repeat || e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229) return;
        e.preventDefault();
        void read();
      }} />
    <p id="fleet-file-stat-path-help" className="text-[var(--taomni-text-muted)]">
      {path && !pathValid ? t("orchestration.fileStatInvalidPath") : t("orchestration.fileStatHint")}
    </p>
    <Button data-testid="fleet-file-stat-read" busy={busy} disabled={busy || vaultBlocked || !pathValid} onClick={() => void read()}>
      {t(busy ? "orchestration.fileStatReading" : "orchestration.fileStatRead")}
    </Button>
    {!vaultBlocked && error && <p data-testid="fleet-file-stat-error" role="alert">{error}</p>}
    {result && ownsSelection() && <div data-testid="fleet-file-stat-result" role="status" className="space-y-1 break-all">
      <p>{t("orchestration.fileStatSize", { bytes: result.sizeBytes })}</p>
      <p>{t("orchestration.fileStatModified", { time: date ?? `${result.modifiedAtUnixMs} Unix ms` })}</p>
    </div>}
  </div>;
}
