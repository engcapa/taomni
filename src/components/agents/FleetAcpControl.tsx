import { invoke } from "@tauri-apps/api/core";
import { useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import {
  acpReceipt, acpView, treePath, treeSize, type AcpItem, type AcpTarget, type AcpView,
} from "../../lib/orchestration/acpControl";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { useAcpDecisionOwner } from "./useAcpDecisionOwner";
import { activeAcpTask } from "./acpSubmissions";
import { ThemedSelect } from "../ThemedSelect";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";

const command = "orchestration_acp_background";
const labels = {
  terminal: "orchestration.acpItemTerminal",
  toolCall: "orchestration.acpItemTool",
  subagent: "orchestration.acpItemChild",
} as const;
const treeModes = {
  waiting: "orchestration.acpTreeWaiting",
  requested: "orchestration.acpTreeRequested",
  ready: "orchestration.acpTreeReady",
  unavailable: "orchestration.acpTreeUnavailable",
} as const;
const notices = {
  waiting: "orchestration.acpAwaitingReceipt",
  unavailable: "orchestration.acpUnavailable",
  unconfirmed: "orchestration.acpUnconfirmed",
  accepted: "orchestration.acpAccepted",
  sent: "orchestration.acpSent",
} as const;

function context(task: OrchestrationTask | undefined) {
  if (!task?.slotHeld || task.dispatchState !== "active" || !task.activeDispatchId
    || (task.acpRecovery !== undefined && task.acpRecovery !== "reconnected")
    || task.state !== "running" || !task.acpBackground?.reported
    || !/^acp-v2(?::.+)?$/i.test(task.agentId.trim())) return null;
  return JSON.stringify([
    task.runId, task.id, task.revision, task.agentId, task.activeDispatchId, task.attemptCount, task.acpRecovery, task.acpBackground,
    task.acpRecoveredHistory, task.acpRecoveredTree, task.parentTaskId, task.requestedScope,
  ]);
}

function currentMembers(task: OrchestrationTask | undefined, view: AcpView) {
  if (!task) return false;
  if (task.acpRecoveredHistory === undefined) return true;
  const live = task.acpBackground;
  if (!live || live.other || task.acpRecovery !== "reconnected"
    || view.items.some((item) => item.parent !== 0 || item.ordinal > 32)) return false;
  const count = (kind: AcpItem["kind"]) => view.items.filter((item) => item.kind === kind).length;
  return live.terminals === count("terminal") && live.toolCalls === count("toolCall") && live.subagents === count("subagent");
}

export function FleetAcpControl({ task }: { task: OrchestrationTask }) {
  const generation = useOrchestrationStore((s) => s.generation);
  const peer = useOrchestrationStore((s) => s.acpV2Peer?.peerRef);
  const tree = useOrchestrationStore((s) => s.acpV2Peer?.backgroundTreeResume === true);
  const mixed = useOrchestrationStore((s) => s.acpV2Peer?.backgroundTreeHistoryResume === true);
  const history = useOrchestrationStore((s) => s.acpV2Peer?.backgroundHistoryResume === true);
  const owner = useOrchestrationStore((s) => s.connected && !s.loading && !!s.subscriptionId && activeAcpTask(s, task.id, "acp.cancel")
    && s.windowLabel === "main" && s.capabilities.includes("acp.cancel"));
  const epoch = useVaultStore((s) => s.securityEpoch);
  const locked = useVaultStore((s) => s.state !== "unlocked" || s.transitionPending || s.requiresUnlock);
  const session = context(task);
  if (task.acpRecoveredHistory !== undefined && !history) return null;
  if (task.acpRecoveredTree !== undefined && (!tree || history)) return null;
  if (task.acpRecoveredTree?.closed && !mixed) return null;
  if (!owner || !peer || locked || !session || !generation || !task.activeDispatchId) return null;
  return <Control key={JSON.stringify([generation, session, epoch, peer])} epoch={epoch} session={session} peer={peer}
    target={{ generation, taskId: task.id, dispatchId: task.activeDispatchId }} />;
}

interface Props {
  target: AcpTarget;
  epoch: number;
  session: string;
  peer: string;
}

function Control({ target, epoch, session, peer }: Props) {
  const t = useT();
  const [view, setView] = useState<AcpView>();
  // The old button can receive another event before React commits a withdrawal.
  const reviewed = useRef<AcpView | undefined>(undefined);
  const [selected, setSelected] = useState("");
  const [notice, setNotice] = useState<keyof typeof notices>();
  const [busy, setBusy] = useState(false);
  const inspect = useRef<HTMLButtonElement>(null);
  const expired = useDeadline(view?.expiresAtMs);
  const chosen = view?.items.find((item) => !item.attempted && String(item.ordinal) === selected);
  const owner = useAcpDecisionOwner({
    target, epoch, peer, capability: "acp.cancel",
    matches(task) {
      const options = useOrchestrationStore.getState().acpV2Peer;
      if (task?.acpRecoveredHistory !== undefined && !options?.backgroundHistoryResume) return false;
      if (task?.acpRecoveredTree && (!options?.backgroundTreeResume || options.backgroundHistoryResume
        || (task.acpRecoveredTree.closed && !options.backgroundTreeHistoryResume))) return false;
      return context(task) === session;
    },
    withdraw(submitted) {
      reviewed.current = undefined;
      setView(undefined);
      setSelected("");
      setNotice((prior) => submitted || prior === "unconfirmed" ? "unconfirmed" : undefined);
    },
  });
  useLayoutEffect(() => {
    const node = inspect.current;
    if (!document.hidden && !busy && (expired || notice) && node?.isConnected && node.ownerDocument.activeElement === node.ownerDocument.body) {
      node.focus({ preventScroll: true });
    }
  }, [busy, expired, notice]);

  function hierarchy(ordinal: number) {
    const path = view?.tree ? treePath(view.tree, ordinal) : [];
    return path.map((n) => t(labels[n.kind], { number: n.ordinal })).join(" → ");
  }
  function describe(item: AcpItem) {
    const label = t(labels[item.kind], { number: item.ordinal });
    const text = view?.tree ? hierarchy(item.ordinal)
      : item.parent ? t("orchestration.acpChildOwner", { item: label, number: item.parent }) : label;
    return item.attempted ? t("orchestration.acpAttempted", { item: text }) : text;
  }
  function clear() {
    reviewed.current = undefined;
    setSelected("");
    setNotice(undefined);
    setView(undefined);
  }
  async function read() {
    const decision = owner.begin(true);
    if (!decision) return;
    setBusy(true);
    clear();
    try {
      const reply = await invoke(command, { request: target });
      if (!owner.current(decision)) return;
      const task = useOrchestrationStore.getState().tasks.find((row) => row.id === target.taskId);
      const tree = task?.acpRecoveredTree && task.acpBackground
        ? { summary: task.acpRecoveredTree, live: task.acpBackground } : undefined;
      const snapshot = acpView(reply, target, tree);
      if (snapshot && currentMembers(task, snapshot)) {
        if (snapshot.expiresAtMs > Date.now() && !owner.verified(decision)) return;
        reviewed.current = snapshot;
        setView(snapshot);
      } else setNotice("unavailable");
    } catch {
      if (owner.current(decision)) setNotice("unavailable");
    } finally {
      if (owner.finish(decision)) setBusy(false);
    }
  }
  async function cancelOne() {
    if (expired || !view || view !== reviewed.current || !chosen || Date.now() >= view.expiresAtMs) return;
    const decision = owner.begin();
    if (!decision) return;
    const { controller } = decision;
    let acknowledged = false;
    const expire = setTimeout(() => controller.abort(), Math.max(0, view.expiresAtMs - Date.now()));
    try {
      const title = t("orchestration.acpCancel");
      const confirmed = await confirmAppDialog({
        title, confirmLabel: title, danger: true, signal: controller.signal,
        message: t(chosen.kind === "subagent" ? "orchestration.acpChildConfirm" : "orchestration.acpConfirm", {
          item: describe(chosen), task: target.taskId,
        }),
      });
      if (!confirmed || controller.signal.aborted || !owner.current(decision) || Date.now() >= view.expiresAtMs) return;
      if (!owner.submit(decision)) return;
      clear();
      setBusy(true);
      const reply = await invoke(command, { request: { ...target,
        answer: { review: view.review, ordinal: chosen.ordinal, confirmed },
      } });
      if (owner.current(decision)) {
        const outcome = acpReceipt(reply, view, chosen);
        acknowledged = outcome !== "unconfirmed";
        setNotice(outcome);
      }
    } catch {
      if (owner.current(decision)) { clear(); setNotice("unconfirmed"); }
    } finally {
      clearTimeout(expire);
      if (owner.finish(decision, acknowledged)) setBusy(false);
    }
  }
  function choose(value: string) {
    if (view && reviewed.current === view && owner.canChoose()) setSelected(value);
  }
  const items = view && !expired && view.items.length > 0 && [
    { value: "", label: t("orchestration.acpChoose"), disabled: false },
    ...view.items.map((item) => ({ value: String(item.ordinal), label: describe(item), disabled: item.attempted })),
  ];
  const status = owner.waiting ? "waiting" : notice ?? (!busy && owner.needsReview ? "unconfirmed" : undefined);
  return <div className="space-y-2">
    <Button data-testid="fleet-acp-inspect" ref={inspect} busy={busy || owner.waiting} onClick={() => void read()}>
      {t("orchestration.acpReview")}
    </Button>
    {status && <p data-testid="fleet-acp-notice" role={status === "unavailable" || status === "unconfirmed" ? "alert" : "status"}>
      {t(notices[status])}
    </p>}
    {expired && <p role="alert">{t("orchestration.acpExpired")}</p>}
    {view?.tree && !expired && <section className="space-y-1" data-testid="fleet-acp-tree-review">
      <p role="status">{t("orchestration.acpTreeReview", { count: view.tree.nodes.length })}</p>
      {view.tree.closed && <p data-testid="fleet-acp-tree-excluded" className="text-[var(--taomni-text-muted)]">
        {t("orchestration.acpTreeExcluded", { count: treeSize(view.tree.closed.total) })}
      </p>}
      <ul className="max-h-48 space-y-1 overflow-auto break-words" tabIndex={0}
        aria-label={t("orchestration.acpTreeList")}>
        {view.tree.nodes.map((row) => <li key={row.ordinal}>
          <bdi>{hierarchy(row.ordinal)}</bdi> · {t(treeModes[row.mode])}
        </li>)}
      </ul>
    </section>}
    {view && !expired && !items && <p role="status">{t("orchestration.acpEmpty")}</p>}
    {items && <>
      <p>{t("orchestration.acpInfo")}</p>
      {items.length <= 12
        ? <label className="block">{t("orchestration.acpItems")}
          <select className="taomni-input w-full" data-testid="fleet-acp-choice" value={selected}
            disabled={busy} onChange={(e) => choose(e.target.value)}>
            {items.map(({ value, label, disabled }) => <option key={value} value={value} disabled={disabled}>{label}</option>)}
          </select>
        </label>
        : <ThemedSelect options={items} label={t("orchestration.acpItems")} className="w-full" disabled={busy}
          value={selected} onChange={choose} testId="fleet-acp-choice" />}
      <Button data-testid="fleet-acp-cancel" disabled={!chosen || busy} variant="danger" onClick={(event) => {
        event.currentTarget.focus({ preventScroll: true });
        void cancelOne();
      }}>
        {t("orchestration.acpCancel")}
      </Button>
    </>}
  </div>;
}
