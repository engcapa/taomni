import { useEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { orchestrationRequest, type OrchestrationRun, type OrchestrationTask } from "../../lib/orchestration/ipc";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";

type Projection = {
  runId: string; taskId: string; dispatchId: string; path: string; projection: string;
  content: string; sourceSha256: string; sourceBytes: number; paragraphs: number;
  omittedParagraphs: number; omittedBodyBlocks: number;
};

function safePath(path: string) {
  return new TextEncoder().encode(path).length <= 1024 && /\.docx$/i.test(path)
    && !/[\\:\x00-\x1f\x7f]/.test(path) && path.split("/").every((part) =>
      part.length > 0 && !part.startsWith(".") && !/[. ]$/.test(part));
}

export function FleetDocxRead({ run, task }: { run: OrchestrationRun; task: OrchestrationTask }) {
  const t = useT();
  const { generation, connected, windowLabel } = useOrchestrationStore();
  const [path, setPath] = useState("");
  const vaultEpoch = useVaultStore((s) => s.securityEpoch);
  const vaultBlocked = useVaultStore((s) => s.state === "locked" || s.transitionPending || s.requiresUnlock);
  const [receipt, setResult] = useState<{ projection: Projection; vaultEpoch: number }>();
  const result = receipt?.vaultEpoch === vaultEpoch && !vaultBlocked ? receipt.projection : undefined;
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const active = useRef(true);
  const request = useRef(0);
  useEffect(() => { active.current = true; return () => { active.current = false; request.current += 1; }; }, []);
  useEffect(() => { request.current += 1; setResult(undefined); setError(""); setBusy(false); }, [vaultEpoch, vaultBlocked]);
  const valid = connected && windowLabel === "main" && run.state === "active" && task.dispatchState === "active"
    && !!task.activeDispatchId && !!task.requestedScope?.includes("viewer.read_docx");
  const ownsSelection = () => {
    const store = useOrchestrationStore.getState();
    const current = store.tasks.find((row) => row.id === task.id);
    const vault = useVaultStore.getState();
    return vault.securityEpoch === vaultEpoch && vault.state !== "locked" && !vault.transitionPending && !vault.requiresUnlock
      && active.current && store.generation === generation && store.connected && store.windowLabel === "main"
      && store.runs.some((row) => row.id === run.id && row.state === "active") && current?.dispatchState === "active"
      && current.activeDispatchId === task.activeDispatchId && current.requestedScope?.includes("viewer.read_docx");
  };
  const read = async () => {
    if (!valid || vaultBlocked || !safePath(path) || busy || !ownsSelection()) return;
    const attempt = ++request.current;
    setBusy(true); setResult(undefined); setError("");
    const current = () => request.current === attempt && ownsSelection();
    try {
      const response = await orchestrationRequest<Projection>("domain.execute", {
        action: "viewer.read_docx", runId: run.id, taskId: task.id, dispatchId: task.activeDispatchId, path,
      });
      if (!current()) return;
      const data = response.result;
      if (!response.ok || !data) {
        const key = response.error?.messageKey;
        setError(key === "orch.error.docxInvalid" ? t("orchestration.docxInvalid")
          : key === "orch.error.docxUnsupported" ? t("orchestration.docxUnsupported")
          : key === "orch.error.outputTooLarge" ? t("orchestration.docxLimit")
          : key === "orch.error.previewOnly" ? key : t("orchestration.docxReadDenied"));
        return;
      }
      if (data.runId !== run.id || data.taskId !== task.id || data.dispatchId !== task.activeDispatchId || data.path !== path
          || data.projection !== "docx-direct-body-paragraph-text-v1" || typeof data.content !== "string"
          || !/^[a-f0-9]{64}$/.test(data.sourceSha256)
          || ![data.sourceBytes, data.paragraphs, data.omittedParagraphs, data.omittedBodyBlocks].every((n) => Number.isSafeInteger(n) && n >= 0)) {
        setError(t("orchestration.docxReadDenied")); return;
      }
      setResult({ projection: data, vaultEpoch });
    } catch { if (current()) setError(t("orchestration.docxReadDenied")); }
    finally { if (active.current && request.current === attempt) setBusy(false); }
  };
  if (!valid) return null;
  return <div className="space-y-2 rounded border border-[var(--taomni-card-border)] p-2">
    <label className="block" htmlFor="fleet-docx-path">{t("orchestration.docxPath")}</label>
    <input id="fleet-docx-path" data-testid="fleet-docx-path" className="taomni-input w-full"
      value={path} disabled={busy || vaultBlocked} placeholder="docs/summary.docx" onChange={(e) => {
        setPath(e.target.value); setResult(undefined); setError("");
      }} />
    <p className="text-[var(--taomni-text-muted)]">{t("orchestration.docxProjectionHint")}</p>
    <Button data-testid="fleet-docx-read" disabled={busy || vaultBlocked || !safePath(path)} onClick={() => void read()}>
      {t(busy ? "orchestration.docxReading" : "orchestration.docxRead")}
    </Button>
    {!vaultBlocked && error && <p data-testid="fleet-docx-error" role="alert">{error}</p>}
    {result && ownsSelection() && <div className="space-y-1" data-testid="fleet-docx-result">
      <p role="status">{t("orchestration.docxProjectionSummary", {
        count: result.paragraphs, omitted: result.omittedParagraphs, blocks: result.omittedBodyBlocks, bytes: result.sourceBytes,
      })}</p>
      <p className="break-all font-mono">SHA-256 · {result.sourceSha256}</p>
      <pre className="max-h-60 overflow-auto whitespace-pre-wrap break-words rounded bg-[var(--taomni-bg)] p-2 font-mono">{result.content}</pre>
    </div>}
  </div>;
}
