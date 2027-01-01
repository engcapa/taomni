import { invoke } from "@tauri-apps/api/core";
import { useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { getLocale, useT } from "../../lib/i18n";
import { interruptReview, interruptSent, type AcpTarget } from "../../lib/orchestration/acpControl";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { useAcpDecisionOwner } from "./useAcpDecisionOwner";
import { activeAcpTask } from "./acpSubmissions";
import { Button } from "../ui/Button";

const command = "orchestration_acp_background";
const labels = {
  waiting: "orchestration.acpAwaitingReceipt",
  verified: "orchestration.acpInterruptVerified",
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
  const ready = useOrchestrationStore((s) => !s.loading && !!s.subscriptionId && activeAcpTask(s, task.id, "acp.interrupt"));
  const unlocked = useVaultStore((s) => s.state === "unlocked");
  const phase = task.acpInterruption;
  if (locked || !owner || !generation || !phase || !/^acp-v2(?::.+)?$/i.test(task.agentId.trim())) return null;
  if (phase !== "available") {
    if (!["requested", "sent", "stopped", "idle", "unconfirmed"].includes(phase)) return null;
    if (disconnected(task)) return <NoticeText phase="unconfirmed" />;
    if (phase === "stopped" && (task.state !== "cancelled" || task.failureReason !== "INTERRUPTED"
      || task.slotHeld || task.activeDispatchId)) return <NoticeText phase="unconfirmed" />;
    return <NoticeText phase={phase} />;
  }
  const context = eligible(task);
  if (!ready || !unlocked || !context || !peer || peer.isolation || !task.activeDispatchId) return null;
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
  const owner = useAcpDecisionOwner({
    target, epoch, peer, capability: "acp.interrupt",
    matches: (task) => !useOrchestrationStore.getState().acpV2Peer?.isolation && eligible(task) === context,
    withdraw(submitted) {
      setNotice((prior) => submitted || prior === "sent" || prior === "unconfirmed" ? "unconfirmed" : undefined);
    },
  });
  const attempted = owner.waiting || owner.needsReview || notice === "sent" || notice === "unconfirmed";
  const status = owner.waiting ? "waiting" : notice ?? (!busy && owner.needsReview ? "unconfirmed" : undefined);
  const canRecheck = owner.needsReview && notice !== "sent";
  useLayoutEffect(() => {
    const node = attempted ? panel.current : button.current;
    if (!document.hidden && notice && !busy && node?.isConnected && node.ownerDocument.activeElement === node.ownerDocument.body) {
      node.focus({ preventScroll: true });
    }
  }, [attempted, busy, notice]);

  async function decide(recheck = false) {
    if (busy || (recheck ? !canRecheck : attempted)) return;
    const decision = owner.begin(recheck);
    if (!decision) return;
    const { controller } = decision;
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      setBusy(true);
      setNotice(undefined);
      const request = { ...target, foreground: true };
      const response = await invoke(command, { request });
      if (!owner.current(decision)) return;
      const view = interruptReview(response, target, Date.now());
      if (!view) throw new Error();
      // Core only issues a running review for a still interruptible turn.
      // Never retain or use this token for the next personal decision.
      if (recheck) {
        if (owner.verified(decision)) setNotice("verified");
        return;
      }
      timer = setTimeout(() => controller.abort(), Math.max(0, view.expiresAtMs - Date.now()));
      const title = t("orchestration.acpInterrupt");
      const confirmed = await confirmAppDialog({
        title, confirmLabel: title, danger: true, signal: controller.signal,
        message: t("orchestration.acpInterruptConfirm", { task: target.taskId }),
      });
      if (!owner.current(decision)) return;
      if (controller.signal.aborted || Date.now() >= view.expiresAtMs) throw new Error();
      if (!confirmed) {
        setNotice("dismissed");
        return;
      }
      clearTimeout(timer);
      if (!owner.submit(decision)) return;
      const receipt = await invoke(command, { request: { ...request,
        answer: { ordinal: 1, confirmed, review: view.review },
      } });
      if (owner.current(decision)) setNotice(interruptSent(receipt, view) ? "sent" : "unconfirmed");
    } catch {
      if (owner.current(decision)) setNotice(decision.submitted ? "unconfirmed" : "unavailable");
    } finally {
      clearTimeout(timer);
      if (owner.finish(decision)) setBusy(false);
    }
  }

  return <div ref={panel} tabIndex={-1} className="space-y-1 text-xs" data-testid="fleet-acp-foreground">
    <p>{t("orchestration.acpInterruptHint")}</p>
    {status && <NoticeText phase={status} />}
    <Button ref={button} data-testid="fleet-acp-interrupt" variant="danger" disabled={busy || attempted}
      busy={owner.waiting || (busy && !canRecheck)} onClick={() => void decide()}>{t("orchestration.acpInterrupt")}</Button>
    {canRecheck && <Button data-testid="fleet-acp-interrupt-recheck" busy={busy}
      onClick={() => void decide(true)}>{t("orchestration.acpInterruptRecheck")}</Button>}
  </div>;
}
