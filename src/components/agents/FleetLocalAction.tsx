import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import {
  canApproveLocal, debugStep, chat, includeGraph, selectedDirectory, publicArchive, publicWordTable, workbookDifferences, publicCells, publicProfile, publicProfiles, publicDirectory, documentOutline, followChapter, isNote, localAction, localTitles, noteRead, type LocalAction, type NoteAction,
} from "../../lib/orchestration/localPlan";
import {
  decideNote, liveNote, noteHistory, noteStates, previewNotes, revokeNote, validNoteQuery,
  type NoteRecord, type NoteReview,
} from "../../lib/orchestration/noteSession";
import { useOrchestrationStore as fleet, type OrchestrationUiState } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { useDeadline } from "./FleetApproval";
import { active as activeSlot } from "./useDisclosureOwner";
import { useObservedOwner } from "./useObservedOwner";
import { FleetSessionDirectory } from "./FleetSessionDirectory";
import { FleetPublicProfiles } from "./FleetPublicProfiles";
import { FleetPublicProfile } from "./FleetPublicProfile";
import { FleetSelectedDirectory } from "./FleetSelectedDirectory";
import { FleetIncludeGraph } from "./FleetIncludeGraph";
import { FleetPublicArchive } from "./FleetPublicArchive";
import { FleetPublicWordTable } from "./FleetPublicWordTable";
import { FleetWorkbookDifferences } from "./FleetWorkbookDifferences";
import { FleetPublicWorkbook } from "./FleetPublicWorkbook";
import { FleetPublicDocument } from "./FleetPublicDocument";
import { FleetLocalChat } from "./FleetLocalChat";
import { FleetDebugStep } from "./FleetDebugStep";
import { FleetWorkspaceJob } from "./FleetWorkspaceJob";

interface Props {
  generation: string;
  epoch: number;
  task: OrchestrationTask;
  readOnly: boolean;
}

export function FleetLocalAction({ action, ...props }: Props & { action: LocalAction }) {
  if (action === documentOutline || action === followChapter) return <FleetPublicDocument {...props} action={action} />;
  if (action === publicDirectory) return <FleetSessionDirectory {...props} />;
  if (action === publicProfiles) return <FleetPublicProfiles {...props} />;
  if (action === debugStep) return <FleetDebugStep {...props} />;
  if (action === publicProfile) return <FleetPublicProfile {...props} />;
  if (action === selectedDirectory) return <FleetSelectedDirectory {...props} />;
  if (action === includeGraph) return <FleetIncludeGraph {...props} />;
  if (action === publicArchive) return <FleetPublicArchive {...props} />;
  if (action === publicWordTable) return <FleetPublicWordTable {...props} />;
  if (action === workbookDifferences) return <FleetWorkbookDifferences {...props} />;
  if (action === publicCells) return <FleetPublicWorkbook {...props} />;
  if (action === chat) return <FleetLocalChat {...props} />;
  return isNote(action) ? <NoteSession action={action} {...props} /> : <FleetWorkspaceJob action={action} {...props} />;
}

type Intent = "preview" | "dismiss" | "share" | "refresh" | "revoke";
type Notice = "notesFailed" | "notesTimedOut" | "notesWithdrawn" | "notesDismissed";

// Public Notes can be used with an empty Vault on the original Core route.
// Binding the exact observed state still retires a previous title/body
// review on any Vault transition or other owner interruption.
function noteOwner(state: OrchestrationUiState, id: string) {
  const tasks = state.tasks.filter((row) => row.id === id);
  const task = tasks[0];
  const auth = vault.getState();
  if (!task || tasks.length !== 1 || task.planOnly || state.selectedTaskId !== id || state.windowLabel !== "main"
    || !state.connected || state.loading || state.error || !state.subscriptionId || !state.generation
    || state.page !== "feed" || state.settingsOpen || state.newRunOpen || document.hidden
    || auth.state === "locked" || auth.requiresUnlock || auth.transitionPending) return null;
  const runs = state.runs.filter((row) => row.id === task.runId);
  const action = localAction(task.requestedScope);
  if (runs.length !== 1 || !isNote(action) || task.parentTaskId || task.requestedScope?.length !== 2
    || !task.requestedScope.includes("worktree:read")
    || (task.activeDispatchId && state.tasks.some((row) => row.id !== id && row.activeDispatchId === task.activeDispatchId))) return null;
  const run = runs[0];
  return JSON.stringify([state.generation, state.subscriptionId, auth.securityEpoch, auth.state, action,
    canApproveLocal(task, state.capabilities, action), task.runId, run.state, run.createdAtMs, run.projectId, run.baseRef,
    task.agentId, task.createdAtMs, task.revision, task.activeDispatchId, task.state, task.dispatchState, task.slotHeld, task.operationId]);
}

function NoteSession(props: Props & { action: NoteAction }) {
  const owner = useObservedOwner(props.task.id, noteOwner);
  const runnable = fleet((s) => {
    const task = s.tasks.find((row) => row.id === props.task.id);
    return !!task && activeSlot(s, { ...props, task }) && canApproveLocal(task, s.capabilities, props.action);
  });
  if (!owner.binding) return null;
  return <NotePanel key={owner.binding} {...props} readOnly={!runnable} ownerCurrent={owner.current} />;
}

function NotePanel({ generation, epoch, task, readOnly, action, ownerCurrent }: Props & { action: NoteAction; ownerCurrent(): boolean }) {
  const t = useT();
  const binding = { generation, taskId: task.id, dispatchId: task.activeDispatchId ?? null };
  const ready = !readOnly && !!binding.dispatchId && task.state === "running" && task.dispatchState === "active";
  const [query, setQuery] = useState("");
  const [rows, setRows] = useState<NoteRecord[]>();
  const [offer, setOffer] = useState<NoteReview>();
  const [confirmed, setConfirmed] = useState(false);
  const [notice, setNotice] = useState<Notice>();
  const [busy, setBusy] = useState<Intent>();
  const sequence = useRef(0);
  const pending = useRef(false);
  const mounted = useRef(false);
  const held = useRef<NoteReview | undefined>(undefined);
  const field = useRef<HTMLInputElement>(null);
  const dismiss = useRef<HTMLButtonElement>(null);
  const refresh = useRef<HTMLButtonElement>(null);
  const focus = useRef<"field" | "dismiss" | "refresh" | null>(null);
  const active = rows?.find((item) => item.dispatchId === binding.dispatchId && liveNote(item));
  const expired = useDeadline(offer?.expiresAtMs);

  function current(ticket: number, approval = false) {
    const owner = fleet.getState();
    const secret = vault.getState();
    const actual = owner.tasks.find((item) => item.id === task.id);
    return mounted.current && ticket === sequence.current && ownerCurrent() && owner.connected && owner.windowLabel === "main"
      && owner.generation === generation && secret.securityEpoch === epoch && !secret.requiresUnlock
      && !secret.transitionPending && secret.state !== "locked" && !!actual && !actual.planOnly
      && task.agentId === actual.agentId && task.runId === actual.runId && task.revision === actual.revision
      && task.activeDispatchId === actual.activeDispatchId && action === localAction(actual.requestedScope)
      && (!approval || (ready && canApproveLocal(actual, owner.capabilities, action)
        && actual.state === "running" && actual.dispatchState === "active"
        && owner.runs.some((run) => run.id === task.runId && run.state === "active")));
  }

  function dismissTicket(review?: NoteReview) {
    if (!review) return;
    // The original ticket may already have expired or been revoked. Do
    // not attempt a new selection, retry or start to recover dismissal.
    try { void decideNote(binding, review, false).catch(() => {}); } catch { /* expired */ }
  }

  function retire() {
    const previous = held.current;
    held.current = undefined;
    dismissTicket(previous);
  }

  function closeReview(message?: Notice) {
    setOffer(undefined);
    setConfirmed(false);
    setNotice(message);
    focus.current = "field";
  }

  useLayoutEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; sequence.current++; retire(); };
  }, []);

  useLayoutEffect(() => {
    if (offer && expired) { retire(); closeReview("notesTimedOut"); }
  }, [offer, expired]);

  useLayoutEffect(() => {
    if (busy || !focus.current) return;
    const next = focus.current === "dismiss" ? dismiss.current : focus.current === "field" ? field.current : null;
    focus.current = null;
    (next ?? refresh.current)?.focus({ preventScroll: true });
  }, [busy, offer, rows, notice]);

  // Pause polling during an owner decision. All replies use the original
  // dispatch and sequence, including replies after task switches.
  useEffect(() => {
    if (busy || offer || (rows && !active) || (!rows && notice === "notesFailed")) return;
    const ticket = sequence.current;
    let stopped = false;
    async function load() {
      if (stopped || !current(ticket)) return;
      try {
        const history = await noteHistory(binding);
        if (!stopped && current(ticket)) setRows(history);
      } catch {
        if (!stopped && current(ticket)) {
          setRows(undefined);
          setNotice("notesFailed");
        }
      }
    }
    const timer = rows ? setTimeout(() => void load(), 1500) : undefined;
    if (!rows) void load();
    return () => { stopped = true; clearTimeout(timer); };
  }, [rows, busy, offer, notice]);

  async function perform(intent: Intent) {
    const needsGrant = intent === "preview" || intent === "share";
    if (pending.current || !current(sequence.current, needsGrant)) return;
    if (needsGrant && (active || !rows || !validNoteQuery(query))) return;
    if (intent === "share" && (!confirmed || !offer || expired)) return;
    const ticket = ++sequence.current;
    pending.current = true;
    setBusy(intent);
    setNotice(undefined);
    try {
      let started: string | undefined;
      if (intent === "preview") {
        const value = await previewNotes(binding, action, query);
        if (!current(ticket, true)) { dismissTicket(value); return; }
        held.current = value;
        setConfirmed(false);
        setOffer(value);
        focus.current = "dismiss";
        return;
      }
      if ((intent === "share" || intent === "dismiss") && offer) {
        const share = intent === "share";
        held.current = undefined;
        closeReview();
        started = await decideNote(binding, offer, share);
        if (!current(ticket, share)) return;
        if (!share) {
          setNotice("notesDismissed");
          return;
        }
        setQuery("");
      }
      if (intent === "revoke" && active) {
        await revokeNote(binding, active.operationId);
        if (!current(ticket)) return;
      }
      const history = await noteHistory(binding);
      if (!current(ticket)) return;
      const matching = (id: string) => history.find((r) => r.dispatchId === binding.dispatchId && r.operationId === id);
      if (started && !matching(started)) throw new Error();
      if (intent === "revoke" && active) {
        const after = matching(active.operationId);
        if (!after || !["cancelling", "revoked", "cancelled"].includes(after.state)) throw new Error();
        if (after.state !== "cancelling") setNotice("notesWithdrawn");
      }
      setRows(history);
      focus.current = "refresh";
    } catch {
      if (current(ticket)) {
        retire();
        closeReview("notesFailed");
        setRows(undefined);
        focus.current = "refresh";
      }
    } finally {
      pending.current = false;
      if (mounted.current && sequence.current === ticket) setBusy(undefined);
    }
  }

  return <section data-testid="fleet-notes" className="min-w-0 space-y-2 rounded border border-[var(--taomni-card-border)] p-3 text-xs">
    <h4 className="font-semibold">{t(localTitles[action])}</h4>
    <p className="text-[var(--taomni-text-muted)]">{t(ready ? "orchestration.notesHint" : "orchestration.notesInactive")}</p>
    {!offer && <div className="flex flex-wrap gap-2">
      <Button data-testid="fleet-notes-refresh" ref={refresh} disabled={!!busy} busy={busy === "refresh"}
        onClick={() => void perform("refresh")}>{t("orchestration.notesRefresh")}</Button>
      {active && active.state !== "cancelling" && <Button data-testid="fleet-notes-revoke" variant="danger"
        disabled={!!busy} onClick={() => void perform("revoke")}>{t("orchestration.notesRevoke")}</Button>}
    </div>}
    {ready && !active && !offer && <fieldset className="min-w-0 space-y-2" disabled={!!busy || !rows}>
      <label className="block">{t(action === noteRead ? "orchestration.notesExact" : "orchestration.notesQuery")}
        <input className="taomni-input w-full" ref={field} data-testid="fleet-notes-query" autoComplete="off"
          spellCheck={false} value={query} maxLength={256} onChange={(e) => { setQuery(e.target.value); setNotice(undefined); }} />
      </label>
      {!!query && !validNoteQuery(query) && <p role="alert">{t("orchestration.notesInvalid")}</p>}
      <Button data-testid="fleet-notes-preview" disabled={!validNoteQuery(query)} busy={busy === "preview"}
        onClick={() => void perform("preview")}>{t("orchestration.notesPreview")}</Button>
    </fieldset>}
    {ready && !active && offer && !expired && <fieldset className="min-w-0 space-y-2" disabled={!!busy}>
      <legend>{t("orchestration.notesReview", { agent: task.agentId, task: task.id })}</legend>
      <div data-testid="fleet-notes-content" className="max-h-64 space-y-1 overflow-auto break-words rounded border border-[var(--taomni-card-border)] p-2">
        {offer.target.action === noteRead ? <>
          <h5 className="font-semibold">{offer.target.title}</h5>
          <p className="whitespace-pre-wrap">{offer.target.body}</p>
        </> : <ol>{offer.target.titles.map((title) => <li key={title}>{title}</li>)}</ol>}
      </div>
      <p>{t("orchestration.notesExpires", { time: new Date(offer.expiresAtMs).toLocaleTimeString() })}</p>
      <label className="flex min-h-6 items-start gap-2">
        <input className="taomni-checkbox" type="checkbox" checked={confirmed} data-testid="fleet-notes-public"
          onChange={(e) => setConfirmed(e.target.checked)} />
        {t("orchestration.notesConfirm")}
      </label>
      <div className="flex flex-wrap gap-2">
        <Button data-testid="fleet-notes-dismiss" ref={dismiss} onClick={() => void perform("dismiss")}>{t("orchestration.notesDismiss")}</Button>
        <Button data-testid="fleet-notes-share" variant="primary" disabled={!confirmed}
          onClick={() => void perform("share")}>{t("orchestration.notesShare")}</Button>
      </div>
    </fieldset>}
    {notice && <p data-testid="fleet-notes-notice" role={notice === "notesFailed" ? "alert" : "status"}>
      {t(("orchestration." + notice) as `orchestration.${Notice}`)}
    </p>}
    <ol data-testid="fleet-notes-history" className="space-y-1 break-words">
      {rows?.map((item) => <li key={item.operationId}>
        {t(noteStates[item.state])} · {new Date(item.updatedAtMs).toLocaleString()} · {item.operationId}
      </li>)}
    </ol>
  </section>;
}
