import { useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import { branchList, readBranches, type BranchPage, type BranchTarget } from "../../lib/orchestration/branchList";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";

type Props = BranchTarget & { project: string; base: string; revision: string };
function active(target: Props, state: ReturnType<typeof fleet.getState>) {
  const task = state.tasks.find((item) => item.id === target.taskId);
  return target.project.startsWith("/") && state.connected && state.windowLabel === "main" && state.page === "feed"
    && state.selectedTaskId === target.taskId && state.capabilities.includes(branchList)
    && state.runs.some((run) => run.id === target.runId && run.state === "active"
      && run.projectId === target.project && run.baseRef === target.base)
    && task?.runId === target.runId && task.activeDispatchId === target.dispatchId
    && task.revision === target.revision && task.dispatchState === "active" && !task.planOnly && task.requestedScope?.length === 2
    && task.requestedScope.includes("worktree:read") && task.requestedScope.includes(branchList);
}

export function FleetBranchList(target: Props) {
  const generation = fleet((s) => s.generation);
  const epoch = vault((s) => s.securityEpoch);
  const allowed = fleet((s) => active(target, s));
  const locked = vault((s) => s.state === "locked" || s.transitionPending || s.requiresUnlock);
  if (!allowed || locked || !generation) return null;
  return <Listing key={JSON.stringify([target, generation, epoch])} target={target} generation={generation} epoch={epoch} />;
}

function Listing({ target, generation, epoch }: { target: Props; generation: string; epoch: number }) {
  const t = useT();
  const [page, setPage] = useState<BranchPage>();
  const [state, setState] = useState<"idle" | "confirm" | "reading" | "failed">("idle");
  const pending = useRef<AbortController | null>(null);
  const read = useRef<HTMLButtonElement>(null);
  const summary = useRef<HTMLParagraphElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const restoring = useRef(false);
  const busy = state === "confirm" || state === "reading";
  useLayoutEffect(() => () => {
    pending.current?.abort();
    pending.current = null;
  }, []);
  useLayoutEffect(() => {
    if (state === "confirm") return;
    const node = busy ? cancel.current : page ? summary.current : state === "failed" || restoring.current ? read.current : null;
    restoring.current = false;
    node?.focus({ preventScroll: true });
  }, [busy, state, page]);

  function clear() {
    pending.current?.abort();
    pending.current = null;
    restoring.current = true;
    setState("idle");
    setPage(undefined);
    read.current?.focus({ preventScroll: true });
  }

  async function request(previous?: BranchPage) {
    if (pending.current || (previous && !previous.next)) return;
    const controller = new AbortController();
    pending.current = controller;
    const current = () => {
      const user = vault.getState();
      const ui = fleet.getState();
      return !controller.signal.aborted && pending.current === controller
        && ui.generation === generation && active(target, ui) && user.securityEpoch === epoch
        && user.state !== "locked" && !user.requiresUnlock && !user.transitionPending;
    };
    try {
      if (!previous) {
        setState("confirm");
        setPage(undefined);
        const allow = await confirmAppDialog({
          title: t("orchestration.branchesRead"), confirmLabel: t("orchestration.branchesConfirm"),
          message: t("orchestration.branchesDecision", { project: target.project, base: target.base }),
          danger: true, signal: controller.signal,
        });
        if (!current()) return;
        if (!allow) {
          restoring.current = true;
          setState("idle");
          return;
        }
      }
      if (!current()) return;
      setState("reading");
      const { runId, taskId, dispatchId } = target;
      const result = await readBranches({ runId, taskId, dispatchId }, previous);
      if (!current()) return;
      if (!result) throw new Error();
      setPage(result);
      setState("idle");
    } catch {
      if (current()) {
        setPage(undefined);
        setState("failed");
      }
    } finally {
      if (pending.current === controller) pending.current = null;
    }
  }

  return <section className="space-y-2" data-testid="fleet-branches" onKeyDown={(event) => {
    if (state === "confirm" || (!page && state === "idle") || event.key !== "Escape"
      || event.repeat || event.nativeEvent.isComposing || event.keyCode === 229) return;
    event.preventDefault();
    event.stopPropagation();
    clear();
  }}>
    <p className="text-[var(--taomni-text-muted)]">{t("orchestration.branchesHelp")}</p>
    <div className="flex flex-wrap gap-2">
      <Button ref={read} data-testid="fleet-branches-read" disabled={busy}
        busy={state === "reading" && !page} onClick={() => void request()}>{t("orchestration.branchesRead")}</Button>
      {page?.next && <Button data-testid="fleet-branches-next" disabled={busy} busy={state === "reading"}
        onClick={() => void request(page)}>{t("orchestration.branchesNext")}</Button>}
      {(page || state === "reading" || state === "failed") && <Button ref={cancel}
        data-testid="fleet-branches-clear" onClick={clear}>{t("orchestration.branchesClear")}</Button>}
    </div>
    {state === "reading" && <p role="status">{t("orchestration.branchesLoading")}</p>}
    {state === "failed" && <p role="alert" data-testid="fleet-branches-error">{t("orchestration.branchesError")}</p>}
    {page && <>
      <p ref={summary} tabIndex={-1} role="status" data-testid="fleet-branches-count">
        {t("orchestration.branchesCount", { shown: page.entries.length, count: page.total })}
      </p>
      <ul data-testid="fleet-branches-list" tabIndex={0} aria-label={t("orchestration.branchesRead")}
        className="max-h-60 space-y-1 overflow-auto break-all">
        {page.entries.map((row) => <li key={row.name} aria-current={row.current ? "true" : undefined}>
          <span className="font-mono">{row.name}</span>{row.current && <strong> · {t("orchestration.branchesCurrent")}</strong>}
        </li>)}
      </ul>
    </>}
  </section>;
}
