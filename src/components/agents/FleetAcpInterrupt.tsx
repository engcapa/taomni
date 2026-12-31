import { invoke } from "@tauri-apps/api/core";
import { useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { getLocale, useT } from "../../lib/i18n";
import { interruptReview, interruptSent, type AcpTarget } from "../../lib/orchestration/acpControl";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";

const command = "orchestration_acp_background";
const labels = {
  requested: "orchestration.acpInterruptPending",
  sent: "orchestration.acpInterruptSent",
  stopped: "orchestration.acpInterruptStopped",
  idle: "orchestration.acpInterruptIdle",
  unconfirmed: "orchestration.acpInterruptUnknown",
  unavailable: "orchestration.acpInterruptUnavailable",
  dismissed: "orchestration.acpInterruptDismissed",
} as const;
type Notice = keyof typeof labels;

function NoticeText({ phase }: { phase: Notice }) {
  const t = useT();
  return <p data-testid="fleet-acp-interrupt-notice" className="text-xs"
    role={phase === "unavailable" || phase === "unconfirmed" ? "alert" : "status"}>{t(labels[phase])}</p>;
}

function eligible(task?: OrchestrationTask) {
  if (!task || disconnected(task) || (task.acpRecovery !== undefined && task.acpRecovery !== "reconnected")
    || task.acpInterruption !== "available" || task.parentTaskId || task.acpBackground
    || task.planOnly || task.dispatchState !== "active" || !task.slotHeld || !task.activeDispatchId
    || task.state !== "running" || !/^acp-v2(?::.+)?$/i.test(task.agentId.trim())
    || task.requestedScope?.length !== 1 || task.requestedScope[0] !== "worktree:read") return null;
  return JSON.stringify([task.runId, task.id, task.revision, task.agentId, task.attemptCount, task.activeDispatchId, task.acpRecovery]);
}

const recoveryLabels = {
  reconnecting: "orchestration.acpReconnecting",
  reconnected: "orchestration.acpReconnected",
  unverified: "orchestration.acpReconnectUnknown",
} as const;

function disconnected(task: OrchestrationTask) {
  return task.dispatchState === "fenced" || task.failureReason === "EXIT_UNVERIFIED";
}

function lastBackground(task: OrchestrationTask, generation: string) {
  const record = task.acpLastBackground;
  if (!record || Object.keys(record).length !== 9 || record.generation !== generation
    || !task.activeDispatchId || task.activeDispatchId !== record.dispatchId || record.runId !== task.runId
    || record.taskId !== task.id || record.revision !== task.revision || !/^[1-9][0-9]*$/.test(record.revision)
    || task.attemptCount !== record.attempt || !Number.isSafeInteger(record.attempt) || record.attempt < 1
    || task.state !== "failed" || task.failureReason !== "EXIT_UNVERIFIED" || task.dispatchState !== "fenced"
    || task.parentTaskId || task.slotHeld !== true || task.retryBlocked !== true
    || task.acpBackground || task.acpRecoveredTree || task.acpRecoveredHistory || task.acpRecovery !== "unverified"
    || (task.acpInterruption !== undefined && task.acpInterruption !== "unconfirmed")
    || !Number.isSafeInteger(record.observedAtMs) || !Number.isSafeInteger(record.disconnectedAtMs)
    || record.observedAtMs <= 0 || record.observedAtMs < task.createdAtMs || record.observedAtMs > record.disconnectedAtMs
    || record.disconnectedAtMs !== task.updatedAtMs || record.disconnectedAtMs > Date.now()
    || !record.root || Object.keys(record.root).length !== 5 || record.root.reported !== true) return null;
  const { terminals, toolCalls, subagents, other } = record.root;
  const counts = [terminals, toolCalls, subagents, other];
  if (!counts.every((n) => Number.isSafeInteger(n) && n >= 0 && n <= 1024)
    || !counts.some((n) => n > 0) || counts.reduce((sum, n) => sum + n, 0) > 1024) return null;
  return {
    terminals, toolCalls, subagents, other,
    observed: new Date(record.observedAtMs).toLocaleString(getLocale()),
    lost: new Date(record.disconnectedAtMs).toLocaleString(getLocale()),
  };
}

export function FleetAcpRecovery({ task }: { task: OrchestrationTask }) {
  const t = useT();
  const generation = useOrchestrationStore((s) => s.connected && s.windowLabel === "main" && s.generation);
  const locked = useVaultStore((s) => s.state === "locked" || s.transitionPending || s.requiresUnlock);
  const phase = task.acpRecovery;
  if (!generation || locked || task.agentId !== "acp-v2" || task.planOnly || !phase || !Object.hasOwn(recoveryLabels, phase)) return null;
  const invalid = disconnected(task)
    || (phase === "reconnecting" && (!task.activeDispatchId || !task.slotHeld || task.dispatchState !== "active"));
  const checked = invalid ? "unverified" : phase;
  const last = lastBackground(task, generation);
  return <>
    <p data-testid="fleet-acp-recovery" className="text-xs"
      role={checked === "unverified" ? "alert" : "status"}>{t(recoveryLabels[checked])}</p>
    {last && <p data-testid="fleet-acp-last-background" className="break-words text-xs" role="status">
      {t("orchestration.acpLastBackground", last)}
    </p>}
  </>;
}

export function FleetAcpInterrupt({ task }: { task: OrchestrationTask }) {
  const owner = useOrchestrationStore((s) => s.connected && s.windowLabel === "main"
    && s.capabilities.includes("acp.interrupt"));
  const generation = useOrchestrationStore((s) => s.generation);
  const peer = useOrchestrationStore((s) => s.acpV2Peer);
  const epoch = useVaultStore((s) => s.securityEpoch);
  const locked = useVaultStore((s) => s.state === "locked" || s.transitionPending || s.requiresUnlock);
  const phase = task.acpInterruption;
  if (locked || !owner || !generation || !phase || !/^acp-v2(?::.+)?$/i.test(task.agentId.trim())) return null;
  if (phase !== "available") {
    if (!Object.hasOwn(labels, phase)) return null;
    if (disconnected(task)) return <NoticeText phase="unconfirmed" />;
    if (phase === "stopped" && (task.state !== "cancelled" || task.failureReason !== "INTERRUPTED"
      || task.slotHeld || task.activeDispatchId)) return <NoticeText phase="unconfirmed" />;
    return <NoticeText phase={phase} />;
  }
  const context = eligible(task);
  if (!context || !peer || peer.isolation || !task.activeDispatchId) return null;
  return <Interrupt key={JSON.stringify([context, generation, epoch, peer.peerRef])}
    target={{ taskId: task.id, dispatchId: task.activeDispatchId, generation }}
    peer={peer.peerRef} epoch={epoch} context={context} />;
}

interface Props {
  target: AcpTarget;
  peer: string;
  epoch: number;
  context: string;
}

function Interrupt({ target, peer, epoch, context }: Props) {
  const t = useT();
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<Notice>();
  const button = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const pending = useRef<AbortController | null>(null);
  const attempted = notice === "sent" || notice === "unconfirmed";
  useLayoutEffect(() => () => {
    pending.current?.abort();
    pending.current = null;
  }, []);
  useLayoutEffect(() => {
    const node = attempted ? panel.current : button.current;
    if (notice && !busy && node?.isConnected && node.ownerDocument.activeElement === node.ownerDocument.body) {
      node.focus({ preventScroll: true });
    }
  }, [attempted, busy, notice]);

  function live(controller: AbortController) {
    const state = useOrchestrationStore.getState();
    const vault = useVaultStore.getState();
    return pending.current === controller && state.generation === target.generation && state.windowLabel === "main"
      && state.connected && state.acpV2Peer?.peerRef === peer && !state.acpV2Peer.isolation
      && state.capabilities.includes("acp.interrupt") && state.selectedTaskId === target.taskId
      && eligible(state.tasks.find((item) => item.id === target.taskId)) === context
      && vault.securityEpoch === epoch && vault.state !== "locked" && !vault.transitionPending && !vault.requiresUnlock;
  }

  async function decide() {
    if (pending.current || busy || attempted) return;
    const controller = new AbortController();
    pending.current = controller;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let requested = false;
    try {
      if (!live(controller)) return;
      setBusy(true);
      setNotice(undefined);
      const request = { ...target, foreground: true };
      const response = await invoke(command, { request });
      if (!live(controller)) return;
      const view = interruptReview(response, target, Date.now());
      if (!view) throw new Error();
      timer = setTimeout(() => controller.abort(), Math.max(0, view.expiresAtMs - Date.now()));
      const title = t("orchestration.acpInterrupt");
      const confirmed = await confirmAppDialog({
        title, confirmLabel: title, danger: true, signal: controller.signal,
        message: t("orchestration.acpInterruptConfirm", { task: target.taskId }),
      });
      if (!live(controller)) return;
      if (controller.signal.aborted || Date.now() >= view.expiresAtMs) throw new Error();
      if (!confirmed) {
        setNotice("dismissed");
        return;
      }
      clearTimeout(timer);
      requested = true;
      const receipt = await invoke(command, { request: { ...request,
        answer: { ordinal: 1, confirmed, review: view.review },
      } });
      if (live(controller)) setNotice(interruptSent(receipt, view) ? "sent" : "unconfirmed");
    } catch {
      if (live(controller)) setNotice(requested ? "unconfirmed" : "unavailable");
    } finally {
      clearTimeout(timer);
      if (pending.current === controller) {
        pending.current = null;
        setBusy(false);
      }
    }
  }

  return <div ref={panel} tabIndex={-1} className="space-y-1 text-xs" data-testid="fleet-acp-foreground">
    <p>{t("orchestration.acpInterruptHint")}</p>
    {notice && <NoticeText phase={notice} />}
    <Button ref={button} data-testid="fleet-acp-interrupt" variant="danger" disabled={busy || attempted}
      busy={busy} onClick={() => void decide()}>{t("orchestration.acpInterrupt")}</Button>
  </div>;
}
