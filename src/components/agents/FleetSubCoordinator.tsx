import { useEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import { orchestrationRequest, type OrchestrationTask } from "../../lib/orchestration/ipc";
import {
  coordinatorParameters, coordinatorReceipt, subCoordinatorOffer, validCoordinatorTitle, type SubCoordinator,
} from "../../lib/orchestration/subCoordinator";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { usd } from "./budgetPeriod";
import { useDeadline } from "./FleetApproval";

type Fleet = ReturnType<typeof useOrchestrationStore.getState>;
type Vault = ReturnType<typeof useVaultStore.getState>;
type Props = { generation: string; task: OrchestrationTask; epoch: number };
const status = {
  created: "orchestration.subCreated",
  denied: "orchestration.subDenied",
  uncertain: "orchestration.subUnknown",
  sending: "orchestration.subSent",
} as const;

function unlocked(vault: Vault, epoch: number) {
  return !vault.requiresUnlock && vault.state !== "locked" && !vault.transitionPending && vault.securityEpoch === epoch;
}

function offer(fleet: Fleet, generation: string, parent: string) {
  if (!generation || fleet.generation !== generation || !fleet.connected || fleet.windowLabel !== "main"
    || fleet.selectedTaskId !== parent) return null;
  const task = fleet.tasks.find((t) => t.id === parent);
  if (!task || !fleet.runs.some((run) => run.id === task.runId && run.state === "active")
    || (task.agentId === "acp-v2" && !fleet.acpV2Peer)) return null;
  return subCoordinatorOffer(task, fleet.capabilities);
}

export function FleetSubCoordinator({ generation, task, epoch }: Props) {
  const available = useVaultStore((s) => unlocked(s, epoch));
  const view = useOrchestrationStore((s) => offer(s, generation, task.id));
  const peer = useOrchestrationStore((s) => task.agentId === "acp-v2" ? s.acpV2Peer?.peerRef : undefined);
  if (!available || !view || view !== task.subCoordinator) return null;
  return <Assignment key={JSON.stringify([generation, epoch, view, peer])}
    view={view} generation={generation} epoch={epoch} peer={peer} />;
}

type AssignmentProps = Omit<Props, "task"> & { view: SubCoordinator; peer?: string };

function Assignment({ generation, view, epoch, peer }: AssignmentProps) {
  const t = useT();
  const [title, setTitle] = useState("");
  const [agreed, setAgreed] = useState(false);
  const [result, setResult] = useState<keyof typeof status>();
  const loading = useOrchestrationStore((s) => s.loading);
  const expired = useDeadline(view.expiresAtMs);
  const input = useRef<HTMLInputElement>(null);
  const consent = useRef<HTMLInputElement>(null);
  const review = useRef<HTMLButtonElement>(null);
  const dialog = useRef<AbortController | null>(null);
  const sent = useRef(false);
  const sequence = useRef(0);
  const valid = validCoordinatorTitle(title);
  const turn = usd(view.turnNano);
  const limit = usd(view.limitNano);

  function current(id: number) {
    const fleet = useOrchestrationStore.getState();
    return sequence.current === id && unlocked(useVaultStore.getState(), epoch)
      && (view.agentId !== "acp-v2" || fleet.acpV2Peer?.peerRef === peer)
      && JSON.stringify(offer(fleet, generation, view.parentTaskId)) === JSON.stringify(view);
  }

  function reset() {
    dialog.current?.abort();
    dialog.current = null;
    if (!sent.current) sequence.current++;
    setTitle("");
    setAgreed(false);
  }

  useEffect(() => {
    const hide = () => { if (document.hidden) reset(); };
    document.addEventListener("visibilitychange", hide);
    return () => {
      sequence.current++;
      dialog.current?.abort();
      document.removeEventListener("visibilitychange", hide);
    };
  }, []);

  useEffect(() => {
    if (expired) reset();
  }, [expired]);

  async function confirm() {
    if (!valid || !agreed || loading || document.hidden || expired || sent.current || dialog.current || !current(sequence.current)) return;
    const id = ++sequence.current;
    const controller = new AbortController();
    dialog.current = controller;
    let timer: number | undefined;
    try {
      const label = t("orchestration.subConfirm");
      const accepted = await confirmAppDialog({
        title: label, confirmLabel: label, danger: true, signal: controller.signal,
        message: t("orchestration.subQuestion", { task: view.parentTaskId, agent: view.agentId, title, turn, limit }),
      });
      if (!accepted || controller.signal.aborted || !current(id) || document.hidden
        || useOrchestrationStore.getState().loading || input.current?.value !== title || !consent.current?.checked) return;
      const requestId = "task-create-" + crypto.randomUUID();
      sent.current = true;
      setTitle("");
      setAgreed(false);
      setResult("sending");
      timer = window.setTimeout(() => {
        if (!current(id)) return;
        sequence.current++;
        setResult("uncertain");
      }, 15_000);
      const response = await orchestrationRequest("task.create", coordinatorParameters(view, title), requestId);
      if (!current(id)) return;
      const outcome = coordinatorReceipt(response, requestId, view.parentTaskId);
      setResult(outcome);
      if (outcome === "created") void useOrchestrationStore.getState().refresh();
    } catch {
      if (current(id)) setResult("uncertain");
    } finally {
      window.clearTimeout(timer);
      if (dialog.current === controller) dialog.current = null;
      if (current(id) && !sent.current && !document.hidden) review.current?.focus({ preventScroll: true });
    }
  }

  return <fieldset data-testid="fleet-sub" aria-busy={result === "sending"}
    className="min-w-0 space-y-2 rounded border border-[var(--taomni-card-border)] p-3 text-sm text-[var(--taomni-text)] [overflow-wrap:anywhere]">
    <legend className="font-medium">{t("orchestration.subLead")}</legend>
    {expired || result ? <>
      <p role="status" data-testid="fleet-sub-status">
        {t(result === "sending" && expired ? status.uncertain : result ? status[result] : "orchestration.subExpired")}
      </p>
      {(expired || result !== "sending") && <Button data-testid="fleet-sub-reload" disabled={loading}
        onClick={() => void useOrchestrationStore.getState().refresh()}>{t("orchestration.subReload")}</Button>}
    </> : <>
      <p data-testid="fleet-sub-source">{t("orchestration.subOwner", {
        agent: view.agentId, task: view.parentTaskId, time: new Date(view.expiresAtMs).toLocaleString(),
      })}</p>
      <p data-testid="fleet-sub-scope">{t("orchestration.subScope")}</p>
      <p data-testid="fleet-sub-budget">{t("orchestration.subBudget", { limit, turn, committed: usd(view.committedNano) })}</p>
      <label className="block space-y-1">
        {t("orchestration.subPrompt")}
        <input ref={input} className="taomni-input w-full" data-testid="fleet-sub-title"
          autoComplete="off" spellCheck={false} value={title} maxLength={513} aria-invalid={!!title && !valid}
          onChange={(e) => { setTitle(e.target.value); setAgreed(false); }} />
      </label>
      {title && !valid
        ? <p role="alert" data-testid="fleet-sub-invalid">{t("orchestration.subInvalid")}</p>
        : <p className="text-[var(--taomni-text-muted)]">{t("orchestration.subHint")}</p>}
      <label className="flex min-h-6 items-center gap-2">
        <input ref={consent} className="taomni-checkbox" type="checkbox" data-testid="fleet-sub-agree"
          disabled={!valid || loading} checked={agreed} onChange={(e) => setAgreed(e.target.checked)} />
        {t("orchestration.subAgree")}
      </label>
      <div className="flex flex-wrap gap-2">
        <Button ref={review} data-testid="fleet-sub-review" disabled={!valid || !agreed || loading}
          onClick={() => void confirm()}>{t("orchestration.subReview")}</Button>
        <Button variant="ghost" data-testid="fleet-sub-clear" disabled={!title && !agreed}
          onClick={() => { reset(); input.current?.focus(); }}>{t("orchestration.subCancel")}</Button>
      </div>
    </>}
  </fieldset>;
}
