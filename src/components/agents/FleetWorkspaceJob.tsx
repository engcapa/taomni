import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { confirmAppDialog } from "../../lib/appDialogs";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import {
  activeJob, cancelJob, canApproveJob, decideJob, inspectJob, jobAction, jobStates, readJobHistory, readRecipes,
  recipeNames, validJobPath, type JobRecord, type Recipe, type WorkspaceAction,
} from "../../lib/orchestration/workspaceJob";
import { useOrchestrationStore, type OrchestrationUiState } from "../../stores/orchestrationStore";
import { useVaultStore } from "../../stores/vaultStore";
import { isLanguage, languageQuery, emptyToken, rename } from "../../lib/orchestration/languageJob";
import { isProject, startProject, validMembers } from "../../lib/orchestration/workspaceProject";
import { FleetHeaderDiscovery, eligibleDiscovery } from "./FleetHeaderDiscovery";
import type { DiscoveredHeaders } from "../../lib/orchestration/headerDiscovery";
import { localTitles } from "../../lib/orchestration/localPlan";
import { headerAction, inspectHeader, startHeader, validHeader, validHeaderSelection } from "../../lib/orchestration/languageHeader";
import { inspectHeaders, startHeaders, validHeaders, type HeadersReceipt } from "../../lib/orchestration/languageHeaders";
import { FleetHeadersFields, useHeadersReview } from "./FleetHeadersReview";
import { inspectRename, startRename, validRenameQuery, validRenameSelection } from "../../lib/orchestration/languageHeaderRename";
import { eligibleRename, FleetHeaderRenamePreview } from "./FleetHeaderRenamePreview";
import { FleetHeaderLocations } from "./FleetHeaderLocations";
import { FleetLanguageFields } from "./FleetLanguageFields";
import { Button } from "../ui/Button";
import { active as activeSlot } from "./useDisclosureOwner";
import { useObservedOwner } from "./useObservedOwner";

interface Props {
  generation: string;
  epoch: number;
  action: WorkspaceAction;
  task: OrchestrationTask;
  readOnly: boolean;
}

// Ordinary build/test (including explicit multi-file projects) has a
// different owner boundary from the specialized header/rename flows below.
// Retire its original source and consent on every observed interruption.
function ordinaryOwner(state: OrchestrationUiState, id: string) {
  const tasks = state.tasks.filter((row) => row.id === id);
  const task = tasks[0];
  const auth = useVaultStore.getState();
  if (!task || tasks.length !== 1 || task.planOnly || state.selectedTaskId !== id || state.windowLabel !== "main"
    || !state.connected || state.loading || state.error || !state.generation || !state.subscriptionId
    || state.page !== "feed" || state.settingsOpen || state.newRunOpen || document.hidden
    || auth.state === "locked" || auth.requiresUnlock || auth.transitionPending) return null;
  const runs = state.runs.filter((row) => row.id === task.runId);
  const action = jobAction(task.requestedScope);
  if (runs.length !== 1 || !action || isLanguage(action) || task.parentTaskId || task.requestedScope?.length !== 2
    || !task.requestedScope.includes("worktree:read")
    || (task.activeDispatchId && state.tasks.some((row) => row.id !== id && row.activeDispatchId === task.activeDispatchId))) return null;
  const run = runs[0];
  return JSON.stringify([state.generation, state.subscriptionId, auth.securityEpoch, auth.state, action,
    canApproveJob(task, state.capabilities, action), task.runId, run.state, run.createdAtMs, run.projectId, run.baseRef,
    task.agentId, task.createdAtMs, task.revision, task.activeDispatchId, task.state, task.dispatchState, task.slotHeld, task.operationId]);
}

export function FleetWorkspaceJob(props: Props) {
  // Keep existing specialized language/header/rename lifecycles unchanged.
  return isLanguage(props.action) ? <WorkspaceJobPanel {...props} /> : <OrdinaryWorkspaceJob {...props} />;
}

function OrdinaryWorkspaceJob(props: Props) {
  const owner = useObservedOwner(props.task.id, ordinaryOwner);
  const runnable = useOrchestrationStore((s) => {
    const task = s.tasks.find((row) => row.id === props.task.id);
    return !!task && activeSlot(s, { ...props, task }) && canApproveJob(task, s.capabilities, props.action);
  });
  if (!owner.binding) return null;
  return <WorkspaceJobPanel key={owner.binding} {...props} readOnly={!runnable} ownerCurrent={owner.current} />;
}

function WorkspaceJobPanel({ generation, epoch, action, task, readOnly, ownerCurrent }: Props & { ownerCurrent?: () => boolean }) {
  const t = useT();
  const binding = { generation, taskId: task.id, dispatchId: task.activeDispatchId ?? null };
  const ready = !readOnly && !!binding.dispatchId && task.state === "running" && task.dispatchState === "active";
  const [tools, setTools] = useState<Recipe[]>([]);
  const [selected, setSelected] = useState("");
  const project = isProject(action);
  const [additional, setAdditional] = useState("");
  const [path, setPath] = useState("");
  const subscription = useOrchestrationStore((s) => s.subscriptionId);
  const allowed = useOrchestrationStore((s) => s.windowLabel === "main" && s.capabilities.includes("lsp.publicHeader"));
  const pairAllowed = ready && allowed && !!subscription && headerAction(action);
  const [pair, setPair] = useState<{ name: string; subscriber: string }>();
  const treeEnabled = useOrchestrationStore((s) => s.windowLabel === "main" && s.capabilities.includes("lsp.publicHeaders"));
  const renaming = action === rename;
  const canRename = useOrchestrationStore((s) => renaming && eligibleRename(s, binding, subscription));
  const headersAllowed = ready && !!subscription && (renaming ? canRename : treeEnabled && headerAction(action));
  const [group, setGroup] = useState<{ names: string; subscriber: string; revoked?: boolean }>();
  const [discover, setDiscover] = useState<{ subscriber: string; revoked: boolean }>();
  const [finding, setFinding] = useState(false);
  const enabled = useOrchestrationStore((s) => eligibleDiscovery(s, binding, action, subscription));
  const canDiscover = (renaming || pairAllowed) && headersAllowed && enabled;
  const staleDiscovery = !!discover && (!canDiscover || discover.subscriber !== subscription || discover.revoked);
  const [receipt, setReceipt] = useState<HeadersReceipt>();
  const { ask, modal } = useHeadersReview();
  const staleGroup = !!group && (!headersAllowed || group.subscriber !== subscription || !!group.revoked);
  const [publicSources, setPublicSources] = useState(false);
  const stalePair = !!pair && (!pairAllowed || pair.subscriber !== subscription);
  const [token, setToken] = useState(emptyToken);
  const composing = useRef(false);
  const language = isLanguage(action);
  const query = language ? languageQuery(action, token) : undefined;
  const [rows, setRows] = useState<JobRecord[]>();
  const [issue, setIssue] = useState<"dismissed" | "invalid">();
  const [busy, setBusy] = useState<"load" | "inspect" | "cancel" | "refresh">();
  const [change, setChange] = useState(0);
  const mounted = useRef(false);
  const pending = useRef(false);
  const serial = useRef(0);
  const abort = useRef<AbortController | null>(null);
  const refresh = useRef<HTMLButtonElement>(null);
  const publicBox = useRef<HTMLInputElement>(null);
  const returnToChoice = useRef(false);
  const active = rows?.find((r) => r.dispatchId === binding.dispatchId && activeJob(r));
  const recipe = tools.find((tool) => tool.recipe === selected);
  const pathValid = !!recipe && validJobPath(path, recipe);
  const invalidRename = renaming && !staleDiscovery && !!token.identifier && !!token.replacement
    && !validRenameQuery(query);
  const files = project ? additional.replace(/\n$/, "").split("\n") : undefined;
  const validFiles = !project || (!!recipe && validMembers(recipe.recipe, path, files));
  const headerValid = !!pair && validHeader(path, pair.name) && validHeaderSelection(query);
  const names = group ? group.names.replace(/\n$/, "").split("\n") : [];
  const headersValid = pathValid && (renaming ? validRenameSelection(path, names, query)
    : validHeaders(path, names) && validHeaderSelection(query));
  const valid = pathValid && validFiles && (!language || !!query)
    && (!pair || (!group && !stalePair && publicSources && headerValid))
    && (!group || (!staleGroup && publicSources && headersValid));

  const lost = useRef<typeof discover>(undefined);
  const withdrawn = useRef<typeof group>(undefined);

  function current(launch = false) {
    const fleet = useOrchestrationStore.getState();
    const vault = useVaultStore.getState();
    const now = fleet.tasks.find((r) => r.id === task.id);
    return mounted.current && (ownerCurrent?.() ?? true) && fleet.connected && fleet.windowLabel === "main" && fleet.generation === generation
      && fleet.selectedTaskId === task.id && fleet.page === "feed"
      && !vault.requiresUnlock && !vault.transitionPending && vault.state !== "locked" && vault.securityEpoch === epoch
      && !!now && now.agentId === task.agentId && now.runId === task.runId && !now.planOnly && now.revision === task.revision
      && now.activeDispatchId === task.activeDispatchId && jobAction(now.requestedScope) === action
      && (!launch || !pair || (pairAllowed && fleet.capabilities.includes("lsp.publicHeader")
        && fleet.subscriptionId === pair.subscriber))
      && (!launch || !discover || (!discover.revoked && lost.current !== discover && !staleDiscovery && vault.state === "unlocked"
        && eligibleDiscovery(fleet, binding, action, discover.subscriber)))
      && (!launch || !group || (headersAllowed && !staleGroup && (renaming
        ? withdrawn.current !== group && vault.state === "unlocked" && eligibleRename(fleet, binding, group.subscriber)
        : fleet.capabilities.includes("lsp.publicHeaders") && fleet.subscriptionId === group.subscriber)))
      && (!launch || (ready && now.state === "running" && now.dispatchState === "active"
        && canApproveJob(now, fleet.capabilities, action) && fleet.runs.some((r) => r.id === task.runId && r.state === "active")));
  }

  // Invalidate synchronously, even if a second store notification restores
  // exactly the old labels and dispatch before React has rendered the first.
  useLayoutEffect(() => {
    const renameGroup = renaming && group;
    if ((!discover || discover.revoked) && (!renameGroup || renameGroup.revoked)) return;
    const guard = () => {
      if (current(true) && !document.hidden) return;
      if (discover) {
        lost.current = discover;
        setDiscover((mode) => mode === discover ? { ...mode, revoked: true } : mode);
      }
      if (renameGroup) {
        withdrawn.current = renameGroup;
        setGroup((mode) => mode === renameGroup ? { ...mode, revoked: true } : mode);
      }
      abort.current?.abort();
    };
    const off = useOrchestrationStore.subscribe(guard);
    const offVault = useVaultStore.subscribe(guard);
    document.addEventListener("visibilitychange", guard);
    guard();
    return () => {
      off();
      offVault();
      document.removeEventListener("visibilitychange", guard);
    };
  }, [discover, staleDiscovery, group, renaming, staleGroup]);

  function clear() {
    setDiscover(undefined);
    setAdditional("");
    setPair(undefined);
    setGroup(undefined);
    setPublicSources(false);
    setTools([]);
    setSelected("");
    setToken(emptyToken);
    setPath("");
    composing.current = false;
  }

  useLayoutEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; serial.current++; abort.current?.abort(); };
  }, []);

  useLayoutEffect(() => {
    if (stalePair || staleGroup) {
      abort.current?.abort();
      setPublicSources(false);
    }
  }, [stalePair, staleGroup]);

  useLayoutEffect(() => {
    if (receipt && (receipt.operationId !== active?.operationId || receipt.subscriptionId !== subscription || !headersAllowed)) {
      setReceipt(undefined);
    }
  }, [receipt, active?.operationId, headersAllowed, subscription]);

  useEffect(() => {
    let done = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const ticket = serial.current;
    const live = () => !done && ticket === serial.current && current() && !pending.current;
    async function read() {
      if (!live()) return;
      try {
        const next = await readJobHistory(binding, action);
        if (!live()) return;
        setRows(next);
        if (next.some(activeJob)) timer = setTimeout(() => void read(), 1500);
      } catch {
        if (live()) {
          setRows(undefined);
          setIssue("invalid");
          clear();
        }
      }
    }
    void read();
    return () => { done = true; clearTimeout(timer); };
  }, [change]);

  useLayoutEffect(() => {
    if (busy || !returnToChoice.current) return;
    returnToChoice.current = false;
    if (document.activeElement === document.body && current(true)) publicBox.current?.focus({ preventScroll: true });
  }, [change, busy]);

  useEffect(() => {
    if (change && !busy && document.activeElement === document.body) refresh.current?.focus({ preventScroll: true });
  }, [busy, change]);

  async function perform(verb: NonNullable<typeof busy>, indexed?: DiscoveredHeaders) {
    const launch = verb === "inspect" || verb === "load";
    if ((verb === "inspect" && (composing.current || !!discover !== !!indexed)) || (finding && !indexed)
      || (indexed && (renaming !== (indexed.view === "publicRename")
        || !discover || indexed.approval.subscriptionId !== discover.subscriber || !valid || !recipe || pair || group))
      || pending.current || !current(launch) || (launch && (!rows || !!active || issue === "invalid"))) {
      if (indexed) void decideJob(binding, indexed.approval.review, false).catch(() => undefined);
      return;
    }
    pending.current = true;
    serial.current++;
    setBusy(verb);
    setIssue(undefined);
    if (verb === "refresh" && (staleDiscovery || (renaming && staleGroup))) clear();
    try {
      let started: string | undefined;
      let confirmed: HeadersReceipt | undefined;
      if (verb === "load") {
        clear();
        const options = await readRecipes(binding, action);
        if (!current(true)) return;
        setTools(options);
      } else if (verb === "inspect" && recipe && valid && (group || (indexed && indexed.view !== "publicHeader"))) {
        const checked = indexed && indexed.view !== "publicHeader" ? indexed.approval
          : await (renaming ? inspectRename : inspectHeaders)(
            binding, group!.subscriber, task.runId, task.agentId, recipe, path, query, names);
        const { review, expiresAtMs, target } = checked;
        const withdraw = () => { void decideJob(binding, review, false).catch(() => undefined); };
        if (!current(true)) { withdraw(); return; }
        const controller = new AbortController();
        abort.current = controller;
        const timeout = setTimeout(() => controller.abort(), Math.max(0, expiresAtMs - Date.now()));
        const decision = await ask(checked, controller.signal).finally(() => { clearTimeout(timeout); abort.current = null; });
        if (!current(true)) { withdraw(); return; }
        if (controller.signal.aborted || Date.now() >= expiresAtMs) { withdraw(); throw new Error(); }
        if (decision) {
          started = await (renaming ? startRename : startHeaders)(binding, checked.subscriptionId, checked, decision);
          if (!current(true)) return;
          confirmed = { operationId: started, subscriptionId: checked.subscriptionId, source: target.sha256,
            query: target.query, members: target.headerSet.members.map((m) => m.sha256) };
          clear();
        } else {
          setPublicSources(false);
          await decideJob(binding, review, false);
          if (!current(true)) return;
          returnToChoice.current = true;
          setIssue("dismissed");
        }
      } else if (verb === "inspect" && recipe && valid) {
        const checked = indexed?.view === "publicHeader" ? indexed.approval : pair
          ? await inspectHeader(binding, pair.subscriber, task.runId, task.agentId, recipe, path, query, pair.name)
          : undefined;
        const { target, review, expiresAtMs } = checked ?? await inspectJob(binding, recipe, path, query, files);
        const header = checked?.target.header;
        const withdraw = () => { void decideJob(binding, review, false).catch(() => undefined); };
        if (!current(true)) { withdraw(); return; }
        const controller = new AbortController();
        abort.current = controller;
        const timeout = setTimeout(() => controller.abort(), Math.max(0, expiresAtMs - Date.now()));
        const allow = await confirmAppDialog({
          signal: controller.signal, danger: true,
          title: t(header ? "orchestration.headerReview" : project ? "orchestration.projectReview" : "orchestration.jobReview"),
          message: t(header ? "orchestration.headerConsent" : project ? "orchestration.projectConsent" : query ? "orchestration.languageConsent" : "orchestration.jobConsent", {
            header: header?.relativePath ?? "", target: header?.input ?? "", headerBytes: header?.bytes ?? 0,
            headerSha: header?.sha256 ?? "", manifest: header?.manifestDigest ?? "",
            run: task.runId, dispatch: binding.dispatchId ?? "",
            input: recipe.input, total: target.project?.bytes ?? 0, digest: target.project?.sha256 ?? "",
            count: (target.project?.files.length ?? 0) + 1,
            files: target.project?.files.map((file) => t("orchestration.projectMember", {
              path: file.relativePath, input: file.input, bytes: file.bytes, sha: file.sha256,
            })).join("\n") ?? "",
            purpose: t(localTitles[action]), line: token.line, column: token.column,
            identifier: token.identifier, replacement: token.replacement || "—",
            task: task.id, agent: task.agentId, path: target.relativePath, bytes: target.bytes, sha: target.sha256,
            command: [recipe.program, ...recipe.args].join(" "), head: target.head, base: target.base,
          }),
          confirmLabel: t(header ? "orchestration.headerRun" : "orchestration.jobRun"),
        }).finally(() => { clearTimeout(timeout); abort.current = null; });
        if (!current(true)) { withdraw(); return; }
        if (controller.signal.aborted || Date.now() >= expiresAtMs) { withdraw(); throw new Error(); }
        started = allow && checked ? await startHeader(binding, checked.subscriptionId, checked)
          : allow && target.project ? await startProject(binding, review, target.project.sha256)
          : await decideJob(binding, review, allow);
        if (!current(true)) return;
        if (allow) clear();
        else {
          setPublicSources(false);
          setIssue("dismissed");
        }
      } else if (verb === "cancel" && active) {
        await cancelJob(binding, active.operationId);
      }
      if (!current()) return;
      const history = await readJobHistory(binding, action);
      if (!current()) return;
      if (started && !history.some((r) => r.operationId === started && r.dispatchId === binding.dispatchId && r.recipe === recipe?.recipe
        && r.view === (indexed?.view ?? (group ? renaming ? "publicRename" : "publicHeaders" : pair ? "publicHeader" : undefined)))) throw new Error();
      if (confirmed) setReceipt(confirmed);
      setRows(history);
    } catch {
      if (current()) {
        clear();
        setIssue("invalid");
        setRows(undefined);
      }
    } finally {
      pending.current = false;
      if (mounted.current) {
        setBusy(undefined);
        setChange((n) => n + 1);
      }
    }
  }

  return <section data-testid="fleet-job" className="min-w-0 space-y-2 rounded border border-[var(--taomni-card-border)] p-3 text-xs">
    <h4 className="font-semibold">{t(localTitles[action])}</h4>
    <p className="text-[var(--taomni-text-muted)]">{t(ready ? project ? "orchestration.projectHint"
      : group && renaming ? "orchestration.headerRenameHint" : headersAllowed && renaming ? "orchestration.headerRenamePlan"
      : group ? "orchestration.headersHint" : pair ? "orchestration.headerHint" : language ? "orchestration.languageHint" : "orchestration.jobHint" : "orchestration.jobInactive")}</p>
    <div className="flex flex-wrap gap-2">
      <Button data-testid="fleet-job-refresh" ref={refresh} disabled={!!busy || finding} busy={busy === "refresh"}
        onClick={() => void perform("refresh")}>{t("orchestration.dbRefresh")}</Button>
      {ready && !active && <Button data-testid="fleet-job-tools" disabled={!!busy || finding || staleDiscovery || !rows || issue === "invalid"}
        busy={busy === "load"} onClick={() => void perform("load")}>{t("orchestration.jobTools")}</Button>}
      {active && active.state !== "cancelling" && <Button data-testid="fleet-job-stop" variant="danger" disabled={!!busy}
        busy={busy === "cancel"} onClick={() => void perform("cancel")}>
        {t(active.state === "ready" ? "orchestration.dbWithdraw" : "orchestration.jobStop")}
      </Button>}
    </div>
    {issue && <p role={issue === "invalid" ? "alert" : "status"} data-testid="fleet-job-notice">
      {t(issue === "invalid" ? "orchestration.jobInvalid" : "orchestration.jobDismissed")}
    </p>}
    {ready && !active && tools.length > 0 && <fieldset disabled={!!busy || finding} className="min-w-0 space-y-2"
      onDrop={(event) => {
        if (project || pair || group || discover) { event.preventDefault(); event.stopPropagation(); }
      }}
      onCompositionStart={() => { composing.current = true; }}
      onCompositionEnd={() => { composing.current = false; }}
      onKeyDown={(e) => {
        const multiline = e.target instanceof HTMLTextAreaElement;
        if ((!multiline && !(e.target instanceof HTMLInputElement)) || composing.current || e.nativeEvent.isComposing || e.keyCode === 229) return;
        if (e.key === "Enter" && e.target instanceof HTMLInputElement && (e.target.type === "checkbox" || e.target.type === "radio")) {
          e.preventDefault();
          e.stopPropagation();
          return;
        }
        if (e.key === "Enter" && (!multiline || e.ctrlKey || e.metaKey)) {
          e.preventDefault();
          e.stopPropagation();
          if (!e.repeat && valid && !busy && !discover) void perform("inspect");
        } else if (e.key === "Escape" && (pair || group || discover || additional || path || Object.values(token).some(Boolean))) {
          e.preventDefault();
          e.stopPropagation();
          setDiscover(undefined);
          if (multiline && additional) { setAdditional(""); return; }
          setAdditional("");
          setPath("");
          setPair(undefined);
          setGroup(undefined);
          setPublicSources(false);
          setToken(emptyToken);
        }
      }}>
      <label className="block">
        {t("orchestration.jobRecipe")}
        <select data-testid="fleet-job-recipe" className="taomni-input w-full" value={selected}
          onChange={(e) => {
            setDiscover(undefined);
            setSelected(e.target.value);
            setPair(undefined);
            setGroup(undefined);
            setPublicSources(false);
            setAdditional("");
            setPath("");
            setToken(emptyToken);
            setIssue(undefined);
          }}>
          <option value="">{t("orchestration.jobSelect")}</option>
          {tools.map((r) => <option key={r.recipe} value={r.recipe}>{t(recipeNames[r.recipe])}</option>)}
        </select>
      </label>
      {recipe && <>
        <p data-testid="fleet-job-command" className="break-all font-mono">{[recipe.program, ...recipe.args].join(" ")}</p>
        <label className="block">
          {t("orchestration.jobFile", { extension: recipe.input.slice(recipe.input.lastIndexOf(".")) })}
          <input type="text" className="taomni-input taomni-mono w-full" data-testid="fleet-job-path"
            spellCheck={false} autoComplete="off" maxLength={512} value={path} aria-invalid={!!path && !pathValid}
            onChange={(e) => {
              if (pair) setPair({ ...pair, name: "" });
              if (group) setGroup({ ...group, names: "" });
              setPublicSources(false);
              setAdditional("");
              setPath(e.target.value);
              setToken(emptyToken);
              setIssue(undefined);
            }} />
        </label>
        {path && !pathValid && <p role="alert" data-testid="fleet-job-path-error">{t("orchestration.jobPathInvalid")}</p>}
        {project && <>
          <label className="block">
            {t("orchestration.projectMembers")}
            <textarea className="taomni-input taomni-mono w-full resize-y" data-testid="fleet-project-members"
              value={additional} rows={4} maxLength={2415} autoComplete="off" spellCheck={false}
              aria-invalid={!!additional && !validFiles} aria-describedby="fleet-project-help"
              onChange={(e) => { setAdditional(e.target.value); setIssue(undefined); }} />
          </label>
          <p id="fleet-project-help" data-testid="fleet-project-help" className="text-[var(--taomni-text-muted)]">
            {t("orchestration.projectNames")}
          </p>
          {additional && !validFiles && <p role="alert" data-testid="fleet-project-invalid">{t("orchestration.projectInvalid")}</p>}
        </>}
        {language && <FleetLanguageFields key={recipe.recipe} action={action} value={token}
          onChange={(draft) => { setToken(draft); setPublicSources(false); setIssue(undefined); }} />}
        {(headersAllowed || group || pairAllowed || pair) && <FleetHeadersFields publicBox={publicBox} renaming={renaming}
          multiple={!!group || (headersAllowed && !stalePair)} pairAllowed={pairAllowed} pair={!!pair} draft={group}
          discovery={canDiscover || discover ? { enabled: canDiscover, selected: !!discover } : undefined}
          choose={(mode) => {
            setDiscover(mode === "discover" && subscription ? { subscriber: subscription, revoked: false } : undefined);
            setPair(mode === "pair" && subscription ? { name: "", subscriber: subscription } : undefined);
            setGroup(mode === "group" && subscription ? { names: "", subscriber: subscription } : undefined);
            setPublicSources(false);
            setIssue(undefined);
          }}
          stale={staleGroup} eligible={headersValid} agent={task.agentId} accepted={publicSources}
          change={(next) => { setGroup(next); setPublicSources(false); setIssue(undefined); }}
          consent={(accepted) => { setPublicSources(accepted); setIssue(undefined); }} />}
        {pair && (stalePair ? <p role="alert">{t("orchestration.jobChanged")}</p> : <>
          <label className="block">{t("orchestration.headerName")}
            <input data-testid="fleet-header-name" className="taomni-input taomni-mono w-full" type="text"
              dir="ltr" autoComplete="off" spellCheck={false} maxLength={68} value={pair.name}
              aria-invalid={!!pair.name && !validHeader(path, pair.name)}
              onChange={(e) => {
                setPair({ ...pair, name: e.target.value });
                setPublicSources(false);
                setIssue(undefined);
              }} />
          </label>
          {!!pair.name && !headerValid && <p data-testid="fleet-header-invalid" role="alert">{t("orchestration.headerInvalid")}</p>}
          <label className="flex min-h-6 items-center gap-2">
            <input data-testid="fleet-header-public" className="taomni-checkbox" type="checkbox"
              disabled={!headerValid || !pathValid} checked={publicSources}
              onChange={(e) => { setPublicSources(e.target.checked); setIssue(undefined); }} />
            {t("orchestration.headerPublic", { agent: task.agentId })}
          </label>
        </>)}
        {discover ? <p className="text-[var(--taomni-text-muted)]" data-testid="fleet-discover-hint"
          role={invalidRename ? "alert" : undefined}>
          {t(staleDiscovery ? "orchestration.jobChanged"
            : invalidRename ? "orchestration.discoverRenameInvalid" : "orchestration.discoverHint")}
        </p> : <Button data-testid="fleet-job-review" variant="primary" disabled={!!busy || !valid} busy={busy === "inspect"}
          onClick={() => void perform("inspect")}>{t(group && renaming ? "orchestration.headerRenameReview"
            : group ? "orchestration.headersReview" : pair ? "orchestration.headerReview" : project ? "orchestration.projectReview" : "orchestration.jobReview")}</Button>}
      </>}
    </fieldset>}
    {discover && !staleDiscovery && query && (renaming ? validRenameQuery(query) : validHeaderSelection(query)) && recipe && valid && !pair && !group
      && rows && !active && issue !== "invalid" && <FleetHeaderDiscovery
        key={JSON.stringify([generation, epoch, task.id, task.runId, task.agentId, task.revision, binding.dispatchId,
          discover.subscriber, recipe.recipe, path, token])}
        source={{ binding, subscriptionId: discover.subscriber, runId: task.runId, agentId: task.agentId,
          recipe, relativePath: path, query }}
        current={() => current(true) && !composing.current} hold={setFinding} busy={!!busy}
        confirm={(selection) => perform("inspect", selection)} />}
    {modal}
    {subscription && active?.state === "ready" && !busy
      && ((pairAllowed && active.view === "publicHeader") || (headersAllowed && active.view === "publicHeaders")) && (
      <FleetHeaderLocations key={JSON.stringify([generation, epoch, task.revision, subscription, active.operationId])}
        binding={binding} subscription={subscription} row={active} receipt={receipt} current={() => current(true)} />
    )}
    {subscription && active?.state === "ready" && !busy && headersAllowed && renaming && active.view === "publicRename" && (
      <FleetHeaderRenamePreview key={JSON.stringify([generation, epoch, task.revision, subscription, active.operationId, active.expiresAtMs])}
        binding={binding} subscription={subscription} row={active} receipt={receipt} current={() => current(true)} />
    )}
    <h5 className="font-medium">{t("orchestration.jobHistory")}</h5>
    {!!rows && !rows.length && <p>{t("orchestration.jobEmpty")}</p>}
    <ol className="space-y-2" data-testid="fleet-job-history">
      {rows?.map((row) => <li key={row.operationId}>
        <p className="text-[var(--taomni-text-muted)]">{new Date(row.updatedAtMs).toLocaleString()} · {t(recipeNames[row.recipe])}</p>
        {row.view === "publicRename" && <p>{t("orchestration.headerRenameHistory")}</p>}
        {row.view === "publicHeaders" && <p>{t("orchestration.headersHistory")}</p>}
        {row.view === "publicHeader" && <p>{t("orchestration.headerHistory")}</p>}
        <p role={row === active ? "status" : undefined}>{t(language && row.state === "ready" ? "orchestration.languageReady"
          : language && row.state === "consumed" ? "orchestration.languageCollected"
          : language && row.state === "failed" ? "orchestration.languageFailed"
          : jobStates[row.state])}</p>
        {row.exitCode !== null && <p>{t("orchestration.jobExit", { code: row.exitCode })}</p>}
        <p className="break-all font-mono">{row.operationId}</p>
      </li>)}
    </ol>
  </section>;
}
