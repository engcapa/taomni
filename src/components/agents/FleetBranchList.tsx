import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { confirmAppDialog } from "../../lib/appDialogs";
import { useT } from "../../lib/i18n";
import { branchList, readBranches, type BranchPage, type BranchTarget } from "../../lib/orchestration/branchList";
import type { OrchestrationUiState } from "../../stores/orchestrationStore";
import { useObservedOwner } from "./useObservedOwner";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";

type Props = BranchTarget & { project: string; base: string; revision: string };
function owner(target: Props, state: OrchestrationUiState) {
  const user = vault.getState();
  // Core permits an empty Vault for non-secret local metadata. A change in
  // initialization status still ends the original disclosure.
  if ((user.state !== "empty" && user.state !== "unlocked") || user.transitionPending || user.requiresUnlock || document.hidden
    || !target.project.startsWith("/") || !state.connected || !state.generation || !state.subscriptionId
    || state.windowLabel !== "main" || state.page !== "feed" || state.error || state.loading
    || state.newRunOpen || state.settingsOpen || state.selectedTaskId !== target.taskId
    || !state.capabilities.includes(branchList)) return null;
  const tasks = state.tasks.filter((item) => item.id === target.taskId);
  const runs = state.runs.filter((row) => row.id === target.runId);
  if (tasks.length !== 1 || runs.length !== 1) return null;
  const task = tasks[0];
  const run = runs[0];
  if (run.state !== "active" || run.projectId !== target.project || run.baseRef !== target.base
    || task.runId !== target.runId || task.activeDispatchId !== target.dispatchId
    || task.revision !== target.revision || task.dispatchState !== "active" || task.planOnly
    || task.requestedScope?.length !== 2 || !task.requestedScope.includes("worktree:read")
    || !task.requestedScope.includes(branchList)) return null;
  return JSON.stringify([state.generation, state.subscriptionId, user.state, user.securityEpoch, target,
    run.createdAtMs, run.policyVersion, run.leadAgent, task.agentId, task.branch,
    task.createdAtMs, task.updatedAtMs, task.state, task.requestedScope]);
}

export function FleetBranchList(target: Props) {
  const resolve = useCallback((state: OrchestrationUiState) => owner(target, state), [target]);
  const authority = useObservedOwner(target.taskId, resolve);
  if (!authority.binding) return null;
  return <Listing key={authority.binding} target={target} authorized={authority.current} />;
}

function Listing({ target, authorized }: { target: Props; authorized(): boolean }) {
  const t = useT();
  const [filter, setFilter] = useState("");
  const [page, setPage] = useState<BranchPage>();
  const [state, setState] = useState<"idle" | "confirm" | "reading" | "failed">("idle");
  const pending = useRef<AbortController | null>(null);
  const read = useRef<HTMLButtonElement>(null);
  const summary = useRef<HTMLParagraphElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const restoring = useRef(false);
  const term = filter.trim().toLowerCase();
  const matched = page?.entries.filter((item) => item.name.toLowerCase().includes(term)) ?? [];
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
    setFilter("");
    setState("idle");
    setPage(undefined);
    read.current?.focus({ preventScroll: true });
  }

  async function request(previous?: BranchPage) {
    if (!authorized() || pending.current || (previous && !previous.next)) return;
    const controller = new AbortController();
    pending.current = controller;
    const current = () => !controller.signal.aborted && pending.current === controller && authorized();
    try {
      if (!previous) {
        setFilter("");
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
        setFilter("");
        setState("failed");
      }
    } finally {
      if (pending.current === controller) pending.current = null;
    }
  }

  return <section className="space-y-2" data-testid="fleet-branches" onKeyDown={(event) => {
    if (state === "confirm" || (!page && state === "idle") || event.key !== "Escape"
      || event.defaultPrevented || event.repeat || event.nativeEvent.isComposing || event.nativeEvent.keyCode === 229) return;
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
        {t(term ? "orchestration.branchesLoaded" : "orchestration.branchesCount",
            { shown: page.entries.length, count: page.total })}
      </p>
      <label className="block space-y-1">
        <span>{t("orchestration.branchesFilter")}</span>
        <input className="taomni-input w-full" type="text" value={filter} disabled={busy} autoComplete="off"
          autoCapitalize="none" spellCheck={false} maxLength={256} data-testid="fleet-branches-filter"
          onChange={(event) => setFilter(event.currentTarget.value)} />
      </label>
      {term && <p role="status" data-testid="fleet-branches-matches">
        {t(matched.length === 1 ? "orchestration.branchesOne" : "orchestration.branchesMany",
          { count: matched.length, loaded: page.entries.length })}
        {page.next && <> {t("orchestration.branchesPartial")}</>}
      </p>}
      {matched.length > 0 && <ul data-testid="fleet-branches-list" tabIndex={0} aria-label={t("orchestration.branchesRead")}
        className="max-h-60 space-y-1 overflow-auto break-all">
        {matched.map((row) => <li key={row.name} aria-current={row.current ? "true" : undefined}>
          <span className="font-mono">{row.name}</span>{row.current && <strong> · {t("orchestration.branchesCurrent")}</strong>}
        </li>)}
      </ul>}
    </>}
  </section>;
}
