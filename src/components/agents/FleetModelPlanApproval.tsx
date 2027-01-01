import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { deepSeekAgent } from "../../lib/orchestration/deepSeekReview";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { modelPlanKey, modelPlanOwner } from "../../stores/modelPlanOwner";
import { useOrchestrationStore as fleet, type OrchestrationUiState } from "../../stores/orchestrationStore";
import { Button } from "../ui/Button";
import { useObservedOwner } from "./useObservedOwner";

const notices = {
  pending: "orchestration.modelPlanPending",
  received: "orchestration.modelPlanReceived",
  rejected: "orchestration.modelPlanRejected",
  unknown: "orchestration.modelPlanUnknown",
} as const;

export function useModelPlanApproval(task: OrchestrationTask | undefined, busy: boolean) {
  const t = useT();
  const [consent, setConsent] = useState<string | null>(null);
  const requested = !!task?.planOnly && task.requestedScope?.includes("model.request") === true;
  const resolve = useCallback((state: OrchestrationUiState, id: string) =>
    modelPlanOwner(state, id, task), [task]);
  const owner = useObservedOwner(requested ? task?.id : undefined, resolve);
  const check = fleet((s) => requested && task ? s.modelPlanChecks[modelPlanKey(s.generation, task.runId)] : undefined);
  const loading = fleet((s) => requested && s.loading);
  const status = owner.binding ? check?.status : undefined;
  const approved = !check && !!owner.binding && consent === owner.binding;
  const box = useRef<HTMLInputElement>(null);
  const retry = useRef<HTMLButtonElement>(null);
  const restore = useRef(false);

  useLayoutEffect(() => {
    setConsent(null);
  }, [owner.binding, check]);
  useLayoutEffect(() => {
    if (!requested) restore.current = false;
    if (!restore.current || busy || !owner.binding || status === "pending") return;
    restore.current = false;
    if (document.activeElement === document.body) (retry.current ?? box.current)?.focus({ preventScroll: true });
  }, [requested, busy, owner.binding, status]);

  function consume() {
    restore.current = true;
    setConsent(null);
  }

  const controls = requested && task && <>
    {owner.binding ? <label className="flex min-h-6 items-center gap-2">
      <input ref={box} className="taomni-checkbox" type="checkbox" data-testid="fleet-approve-model"
        checked={approved} disabled={busy || !!check} onChange={(event) => {
          if (!busy && !check && owner.current()) setConsent(event.target.checked ? owner.binding : null);
        }} />
      {t("orchestration.modelPlanApprove")}
      {task.agentId === "Codex" && t("orchestration.modelResponses")}
      {task.agentId === "ACP · Gemini" && t("orchestration.geminiPlan")}
      {task.agentId === deepSeekAgent && t("orchestration.deepSeekPlan")}
    </label> : !loading && <p role="alert" className="text-xs">{t("orchestration.modelPlanUnavailable")}</p>}
    {status && <p role={status === "unknown" || status === "rejected" ? "alert" : "status"}
      className="text-xs" data-testid="fleet-model-plan-status">{t(notices[status])}</p>}
    {status && status !== "pending" && <Button ref={retry} data-testid="fleet-model-plan-recheck"
      disabled={busy} onClick={() => {
        if (!owner.current() || busy) return;
        consume();
        void fleet.getState().refresh();
      }}>{t("orchestration.modelPlanRecheck")}</Button>}
  </>;

  return {
    controls, requested, check, consume,
    clear: () => setConsent(null),
    missing: requested && !approved,
    current: () => !requested || (approved && owner.current()),
  };
}
