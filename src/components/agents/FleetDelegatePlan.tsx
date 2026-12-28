import { useEffect, useState } from "react";
import { useT } from "../../lib/i18n";
import { canDelegate, delegationReview, invalidDelegateReview, validDelegateBudget } from "../../lib/orchestration/delegatePlan";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { nanoUsd } from "../../lib/orchestration/nanoUsd";
import { useOrchestrationStore } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { usd } from "./budgetPeriod";

export function useDelegateDraft(lead: string, enabled: boolean, conflict: boolean) {
  const t = useT();
  const [identity, setIdentity] = useState<string>();
  const [total, setTotal] = useState("");
  const [turn, setTurn] = useState("");
  const generation = useOrchestrationStore((s) => s.generation);
  const epoch = useVaultStore((s) => s.securityEpoch);
  const key = JSON.stringify([lead, generation, epoch]);
  const selected = identity !== undefined;
  const budget = { limitNano: nanoUsd(total), turnNano: nanoUsd(turn) };
  const valid = !selected || (enabled && !conflict && identity === key && validDelegateBudget(budget));
  const reset = () => {
    setIdentity(undefined);
    setTotal("");
    setTurn("");
  };
  function options(busy: boolean) {
    if (!enabled && !selected) return null;
    return <div className="space-y-2">
      <label className="flex min-h-6 items-center gap-2">
        <input type="checkbox" data-testid="fleet-request-delegate" className="taomni-checkbox"
          checked={selected} disabled={busy || (!selected && conflict)}
          onChange={(e) => { if (e.target.checked) setIdentity(key); else reset(); }} />
        {t("orchestration.delegateRequest")}
      </label>
      {selected && (enabled && identity === key ? <>
        <p>{t("orchestration.delegateHint")}</p>
        <div className="grid gap-2 sm:grid-cols-2">
          <label>{t("orchestration.delegateLimit")}
            <input className="taomni-input w-full" inputMode="decimal" autoComplete="off" disabled={busy}
              value={total} onChange={(e) => setTotal(e.target.value)} data-testid="fleet-delegate-limit" />
          </label>
          <label>{t("orchestration.delegateTurn")}
            <input className="taomni-input w-full" inputMode="decimal" autoComplete="off" disabled={busy}
              value={turn} onChange={(e) => setTurn(e.target.value)} data-testid="fleet-delegate-turn" />
          </label>
        </div>
        {!valid && <p role="status" data-testid="fleet-delegate-invalid">{t("orchestration.delegateInvalid")}</p>}
      </> : <p role="alert">{t("orchestration.delegateStale")}</p>)}
    </div>;
  }
  return { selected, valid, reset, options, budget: selected && valid ? budget : undefined };
}

export function useDelegateReview(task: OrchestrationTask | undefined, busy: boolean) {
  const t = useT();
  const [decision, setDecision] = useState<string>();
  const epoch = useVaultStore((s) => s.securityEpoch);
  const locked = useVaultStore((s) => s.state === "locked" || s.transitionPending || s.requiresUnlock);
  const generation = useOrchestrationStore((s) => s.generation);
  const enabled = useOrchestrationStore((s) => s.connected && s.windowLabel === "main"
    && canDelegate(task?.agentId ?? "", s.capabilities)
    && (task?.agentId !== "acp-v2" || !!s.acpV2Peer));
  const required = task?.requestedScope?.includes("delegate.task");
  const stale = useOrchestrationStore((s) => s.loading || invalidDelegateReview(s.error));
  const plan = enabled && !locked ? delegationReview(task) : null;
  const key = !stale && task && plan ? JSON.stringify([generation, epoch, task.id, task.runId, task.agentId, task.revision, plan]) : undefined;
  useEffect(() => { setDecision(undefined); }, [key]);
  const approved = !!key && key === decision;
  const control = required && (task && plan ? <div className="space-y-1">
    <p>{t("orchestration.delegateHint")}</p>
    <label className="flex min-h-6 items-center gap-2" data-testid="fleet-delegate-summary">
      <input className="taomni-checkbox" type="checkbox" data-testid="fleet-approve-delegate"
        checked={approved} disabled={busy || stale} onChange={(e) => setDecision(e.target.checked ? key : undefined)} />
      {t("orchestration.delegateReview", {
        agent: task.agentId, total: usd(plan.budget.limitNano), turn: usd(plan.budget.turnNano),
      })}
    </label>
  </div> : <p role="alert">{t("orchestration.delegateStale")}</p>);
  return { control, missing: required && !approved, review: approved ? plan?.review : undefined };
}
