import { useEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { orchestrationRequest, type OrchestrationRun, type OrchestrationTask } from "../../lib/orchestration/ipc";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { Button } from "../ui/Button";
import { Modal } from "../ui/Modal";

type Props = { run: OrchestrationRun; task: OrchestrationTask; onClose: () => void };
type Budget = { limitNano: string; settledNano: string; reservedNano: string; unknownNano: string };
type Preview = { headOid: string; branch: string; changedFiles: string[]; steps: { step: string }[] };
type Checkpoint = { treeOid: string; skippedFiles: string[] };

export function nanoUsd(input: string) {
  if (!/^\d{1,9}(\.\d{1,9})?$/.test(input)) return "";
  const [whole, decimal = ""] = input.split(".");
  const amount = BigInt(whole + decimal.padEnd(9, "0"));
  return amount > 0n ? amount.toString() : "";
}

function usd(nano: string) {
  const digits = nano.padStart(10, "0");
  return (digits.slice(0, -9) + "." + digits.slice(-9)).replace(/\.?0+$/, "");
}

const field = "w-full rounded border border-[var(--taomni-card-border)] bg-[var(--taomni-bg)] p-2 text-[var(--taomni-text)]";
export function FleetRunTools({ run, task, onClose }: Props) {
  const t = useT();
  const { generation, connected, tasks, refresh } = useOrchestrationStore();
  const [amount, setAmount] = useState("");
  const [models, setModels] = useState("");
  const [preview, setPreview] = useState<Preview>();
  const [checkpoint, setCheckpoint] = useState<Checkpoint>();
  const [repoId, setRepoId] = useState("");
  const [number, setNumber] = useState("");
  const [schedule, setSchedule] = useState("");
  const [message, setMessage] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const pending = useRef(false);
  const mounted = useRef(false);
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);
  const { id: runId, projectId: repoRoot, baseRef, objective } = run;
  const scopeKey = "run:" + runId;
  const limitNano = nanoUsd(amount);
  const modelIds = models.split("\n").map((s) => s.trim()).filter(Boolean);
  const prKey = repoId + "#" + number;
  const trigger = "cron-" + runId;
  const group = tasks.filter((row) => row.runId === runId);
  const ready = !task.planOnly && run.leadAgent !== "Taomni Built-in";
  const submit = async <T,>(command: string, params: Record<string, unknown>, format: (data: T) => string) => {
    if (pending.current || !connected) return;
    pending.current = true;
    setBusy(true);
    setMessage("");
    setError("");
    try {
      const response = await orchestrationRequest<T>(command, params);
      if (!mounted.current || generation !== useOrchestrationStore.getState().generation) return;
      if (!response.ok || !response.result) {
        setError(response.error?.messageKey ?? t("orchestration.readFailure"));
        return;
      }
      setMessage(format(response.result));
      if (command.startsWith("race.")) await refresh();
    } catch {
      setError(t("orchestration.readFailure"));
    } finally {
      pending.current = false;
      setBusy(false);
    }
  };
  const receipt = (id: string) => t("orchestration.receipt", { id });
  const watch = (mode: "start" | "pause" | "resume") => submit<{ prKey: string }>("pr.watch", {
    mode, prKey, runId, taskId: task.id, repoId, prNumber: Number(number), headOid: preview?.headOid, baseRef,
  }, (r) => receipt(r.prKey));
  return <Modal title={t("orchestration.runTools")} testId="fleet-tools-modal"
    initialFocus='[data-testid="fleet-limit"]' onCancel={() => { if (!busy) onClose(); }}
    closeLabel={t("orchestration.settingsClose")}
    footer={<Button data-testid="fleet-tools-close" disabled={busy} onClick={onClose}>{t("orchestration.settingsClose")}</Button>}>
    <div className="space-y-3 break-words text-xs text-[var(--taomni-text)]">
      <p>{objective}</p>
      <p>{t("orchestration.projectRoot")} · {repoRoot} · {baseRef}</p>
      <fieldset className="space-y-3" disabled={busy || !connected}>
        <label className="block">{t("orchestration.limitUsd")}
          <input className={field} data-testid="fleet-limit" inputMode="decimal" value={amount}
            onChange={(e) => setAmount(e.target.value)} />
        </label>
        <div className="flex flex-wrap gap-2">
          <Button data-testid="fleet-budget-set" disabled={!limitNano}
            onClick={() => void submit<{ limitNano: string }>("budget.set", { scopeKey, limitNano },
              (r) => receipt("$" + usd(r.limitNano)))}>{t("orchestration.saveLimit")}</Button>
          <Button data-testid="fleet-budget-read" onClick={() => void submit<Budget>("budget.status", { scopeKey },
            (r) => t("orchestration.balance", { limit: usd(r.limitNano), spent: usd(r.settledNano),
              reserved: usd(r.reservedNano), unknown: usd(r.unknownNano) }))}>{t("orchestration.checkLimit")}</Button>
        </div>
        <Button data-testid="fleet-capture" onClick={() => void submit<Checkpoint>("checkpoint.capture",
          { repoRoot, threadId: task.id, turnId: crypto.randomUUID() }, (r) => {
            setCheckpoint(r);
            return t("orchestration.skippedFiles", { count: r.skippedFiles.length });
          })}>{t("orchestration.capture")}</Button>
        {checkpoint && <div>
          <p className="font-mono">{checkpoint.treeOid}</p>
          <Button data-testid="fleet-restore" onClick={() => void submit<{ restoredPath: string }>("checkpoint.restore",
            { repoRoot, treeOid: checkpoint.treeOid, mode: "new_worktree" }, (r) => receipt(r.restoredPath))}>
            {t("orchestration.restore")}</Button>
        </div>}
        {ready && task.requestedScope?.includes("worktree:write") && run.state === "active" && <>
          <label className="block">{t("orchestration.models")}
            <textarea className={field} rows={2} value={models} onChange={(e) => setModels(e.target.value)} />
          </label>
          <Button data-testid="fleet-race-create" disabled={!limitNano || modelIds.length !== 2 || new Set(modelIds).size !== 2}
            onClick={() => void submit<{ raceId: string }>("race.create",
              { runId, repoRoot, baseRef: task.baseCommit ?? baseRef, objective, models: modelIds, perModelBudgetNano: limitNano },
              (r) => receipt(r.raceId))}>{t("orchestration.raceStart")}</Button>
        </>}
        {group.filter((row) => row.openRaceId).map((row) => <Button key={row.id} disabled={row.state !== "completed"}
          onClick={() => void submit<{ winnerTaskId: string }>("race.select", { raceId: row.openRaceId, winnerTaskId: row.id },
            (r) => receipt(r.winnerTaskId))}>{t("orchestration.selectWinner", { name: row.title })}</Button>)}
        <div>
          <Button data-testid="fleet-pr-preview" onClick={() => {
            setPreview(undefined);
            void submit<Preview>("pr.preview", { repoRoot, baseRef, title: objective.split("\n")[0] },
              (r) => { setPreview(r); return r.steps.map((s) => s.step).join(" → "); });
          }}>{t("orchestration.prPreview")}</Button>
          {preview && <p>{preview.branch} · {preview.headOid} · {preview.changedFiles.join(", ")}</p>}
        </div>
        {!task.parentTaskId && <div className="space-y-2">
          <label className="block">{t("orchestration.prRepo")}
            <input className={field} value={repoId} onChange={(e) => setRepoId(e.target.value)} />
          </label>
          <label className="block">{t("orchestration.prNumber")}
            <input className={field} inputMode="numeric" value={number} onChange={(e) => setNumber(e.target.value)} />
          </label>
          <fieldset className="flex flex-wrap gap-2" disabled={!/^[\w.-]+\/[\w.-]+$/.test(repoId) || !/^[1-9]\d{0,9}$/.test(number)}>
            <Button disabled={!preview} onClick={() => void watch("start")}>{t("orchestration.watchStart")}</Button>
            <Button onClick={() => void watch("pause")}>{t("orchestration.watchPause")}</Button>
            <Button onClick={() => void watch("resume")}>{t("orchestration.watchResume")}</Button>
          </fieldset>
        </div>}
        {ready && task.requestedScope?.includes("worktree:write") && <div className="space-y-2">
          <label className="block">{t("orchestration.cronSchedule")}
            <input className={field} value={schedule} placeholder="0 9 * * *" onChange={(e) => setSchedule(e.target.value)} />
          </label>
          <Button disabled={!schedule.trim()} onClick={() => void submit<{ triggerId: string }>("trigger.register",
            { id: trigger, kind: "cron", projectId: repoRoot, timezone: "UTC", schedule,
              templateObjective: objective, leadAgent: run.leadAgent, baseRef }, (r) => receipt(r.triggerId))}>
            {t("orchestration.cronStart")}</Button>
          <Button onClick={() => void submit<{ triggerId: string }>("trigger.register", { id: trigger, enabled: false },
            (r) => receipt(r.triggerId))}>{t("orchestration.cronPause")}</Button>
        </div>}
      </fieldset>
      {message && <p role="status" data-testid="fleet-tools-result">{message}</p>}
      {error && <p role="alert">{error}</p>}
    </div>
  </Modal>;
}
