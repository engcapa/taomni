import { FileClock, History, Redo2 } from "lucide-react";
import { useId, useLayoutEffect, useRef, useState } from "react";
import { useLocale, useT } from "../../lib/i18n";
import { noteBody, type NoteOwner } from "../../lib/orchestration/noteOwner";
import {
  applyVersion, canRedo, canUndo, dismissVersion, noteVersions, openVersion, previewRetained, previewVersion,
  type VersionMode, type VersionPage, type VersionReceipt, type VersionView,
} from "../../lib/orchestration/noteVersion";
import { publishNotesChange, subscribeNotesChanges } from "../../lib/notes/notesChanges";
import { editorGeneration, observeNotesOwnership, reserveNotesCommit } from "../../stores/notesEditorOwnership";
import { useNotesContentStore as buffers } from "../../stores/notesContentStore";
import { hasProtectedNoteDraft } from "../../stores/notesContentRecovery";
import { useNotesTaskStore as tasks } from "../../stores/notesTaskStore";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { IconButton } from "../ui/IconButton";
import { Modal } from "../ui/Modal";
import { NoteRetentionReview } from "./NoteRetentionReview";

interface Target extends NoteOwner {
  multiple: boolean;
  timeline?: boolean;
  retained?: boolean;
  epoch: number;
  opener: HTMLElement;
}

function matches(target: Target) {
  const s = fleet.getState();
  const v = vault.getState();
  return s.generation === target.generation && s.subscriptionId === target.subscriptionId
    && !s.loading && s.connected && s.windowLabel === "main" && s.capabilities.includes("notes.ownerVersion")
    && (!target.multiple || (s.capabilities.includes("notes.ownerHistory") && s.capabilities.includes("notes.ownerWrite")))
    && (!target.timeline || (target.multiple && s.capabilities.includes("notes.ownerRedo")))
    && (!target.retained || (target.timeline && s.capabilities.includes("notes.ownerRetained")))
    && target.epoch === v.securityEpoch && v.state === "unlocked" && !v.transitionPending && !v.requiresUnlock;
}

export function FleetNoteVersions() {
  const t = useT();
  const epoch = vault((s) => s.securityEpoch);
  const unlocked = vault((s) => s.state === "unlocked" && !s.transitionPending && !s.requiresUnlock);
  const generation = fleet((s) => s.generation);
  const subscriptionId = fleet((s) => s.subscriptionId);
  const allowed = fleet((s) => s.windowLabel === "main" && s.connected && !s.loading && s.capabilities.includes("notes.ownerVersion"));
  const historyAllowed = fleet((s) => s.capabilities.includes("notes.ownerHistory") && s.capabilities.includes("notes.ownerWrite"));
  const timelineAllowed = fleet((s) => s.capabilities.includes("notes.ownerRedo"));
  const retained = fleet((s) => s.capabilities.includes("notes.ownerRetained"));
  const [target, setTarget] = useState<Target>();
  useLayoutEffect(() => {
    if (target && !matches(target)) setTarget(undefined);
  }, [target, epoch, unlocked, generation, subscriptionId, allowed, historyAllowed, timelineAllowed, retained]);
  if (!allowed || !generation || !subscriptionId || !unlocked) return null;
  return <>
    <IconButton data-testid="fleet-note-version-open" label={t("orchestration.noteVersionOpen")}
      className="taomni-btn px-1.5 py-1"
      onClick={(e) => setTarget({ epoch, generation, subscriptionId, multiple: false, opener: e.currentTarget })}>
      <FileClock className="size-3.5" />
    </IconButton>
    {historyAllowed && <IconButton data-testid="fleet-note-history-open" label={t("orchestration.noteHistoryOpen")}
      className="taomni-btn px-1.5 py-1"
      onClick={(e) => setTarget({ epoch, generation, subscriptionId, multiple: true, opener: e.currentTarget })}>
      <History className="size-3.5" />
    </IconButton>}
    {historyAllowed && timelineAllowed && <IconButton data-testid="fleet-note-timeline-open" label={t("orchestration.noteTimelineOpen")}
      className="taomni-btn px-1.5 py-1"
      onClick={(e) => setTarget({ epoch, generation, subscriptionId, multiple: true, timeline: true, retained, opener: e.currentTarget })}>
      <Redo2 className="size-3.5" />
    </IconButton>}
    {target && matches(target) && <Versions key={target.timeline ? "timeline" : target.multiple ? "history" : "version"}
      target={target} close={() => setTarget(undefined)} />}
  </>;
}

function protectedContent(view: VersionView) {
  const content = buffers.getState();
  const task = tasks.getState();
  const id = view.noteId;
  const doc = content.documents[id];
  return !!content.recoveryError || hasProtectedNoteDraft(id, content.documents)
    || !!task.pending[id] || !!task.errors[id] || !!doc?.saving || !!doc?.dirty || !!doc?.error
    || (!!doc && (doc.title !== view.title || doc.body !== view.before
      || doc.saved.title !== view.title || doc.saved.body !== view.before));
}

type Action = "history" | "next" | VersionMode | "preview" | "discard" | "commit";
const failures = {
  invalid: "orchestration.noteVersionInvalid", editor: "orchestration.noteVersionEditor",
  stale: "orchestration.noteOwnerStale", expired: "orchestration.noteOwnerExpired",
  failed: "orchestration.noteVersionFailed",
} as const;
const states = {
  reviewable: "orchestration.noteVersionAvailable", retired: "orchestration.noteVersionRetired",
  unverified: "orchestration.noteVersionUnverified",
} as const;
const kinds = {
  create: "orchestration.noteVersionCreated", update: "orchestration.noteVersionUpdated",
  redo: "orchestration.noteTimelineRedone",
  undo: "orchestration.noteVersionRestored", archive: "orchestration.noteVersionArchived",
} as const;

function Versions({ target, close }: { target: Target; close: () => void }) {
  const t = useT();
  const { locale } = useLocale();
  const uid = useId();
  const [page, setPage] = useState<VersionPage>();
  const [choice, setChoice] = useState("");
  const [view, setView] = useState<VersionView>();
  const [draft, setDraft] = useState("");
  const [consent, setConsent] = useState(false);
  const [historyAccepted, setHistoryAccepted] = useState(false);
  const [redoAccepted, setRedoAccepted] = useState(false);
  const reviewed = consent && historyAccepted && (!target.timeline || redoAccepted);
  const discardsCopies = target.timeline && (view?.retention?.evicted || view?.retention?.redo?.evicted);
  const hasTimeline = fleet((s) => s.capabilities.includes("notes.ownerRedo")
    && s.capabilities.includes("notes.ownerWrite") && s.capabilities.includes("notes.ownerHistory"));
  const [problem, setProblem] = useState<keyof typeof failures>();
  const [unknown, setUnknown] = useState<string>();
  const [receipt, setReceipt] = useState<VersionReceipt>();
  const [pending, setPending] = useState<Action>();
  const picker = useRef<HTMLSelectElement>(null);
  const input = useRef<HTMLTextAreaElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const prior = useRef<{ view: VersionView; observed: number } | undefined>(undefined);
  const busy = useRef<Action | undefined>(undefined);
  const alive = useRef(false);
  const live = () => alive.current && matches(target);
  const selected = page?.items.find((row) => row.state === "reviewable" && row.versionId === choice);
  const withdraw = (v: VersionView) => dismissVersion(target, v.review, v).catch(() => undefined);
  const time = (n: number) => new Date(n).toLocaleString(locale);

  function clear() {
    prior.current = undefined;
    setView(undefined);
    setChoice("");
    setDraft("");
    setConsent(false);
    setHistoryAccepted(false);
    setRedoAccepted(false);
  }

  useLayoutEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      if (prior.current && busy.current !== "commit") void withdraw(prior.current.view);
    };
  }, [target]);

  useLayoutEffect(() => {
    if (pending) return;
    if (view?.status === "source") input.current?.focus();
    else if (view || receipt || unknown) cancel.current?.focus();
    else if (page) (picker.current ?? cancel.current)?.focus();
  }, [pending, view, page, receipt, unknown, problem]);

  // A clean editor opened and closed during review also changes ownership.
  useLayoutEffect(() => {
    if (!view) return;
    const refuse = (reason: keyof typeof failures) => {
      if (!live() || busy.current === "commit" || prior.current?.view !== view) return;
      void withdraw(view);
      clear();
      setProblem(reason);
    };
    const check = () => {
      if (editorGeneration() !== prior.current?.observed || protectedContent(view)) refuse("editor");
    };
    const stops = [buffers.subscribe(check), tasks.subscribe(check), observeNotesOwnership(check),
      subscribeNotesChanges(() => refuse("stale"))];
    window.addEventListener("storage", check);
    const timer = window.setTimeout(() => refuse("expired"), Math.max(0, view.expiresAtMs - Date.now()));
    check();
    return () => {
      for (const stop of stops) stop();
      window.removeEventListener("storage", check);
      window.clearTimeout(timer);
    };
  }, [view, target]);

  async function submit(current: VersionView, observed: number) {
    const lease = reserveNotesCommit(observed, current.expiresAtMs);
    if (!lease) {
      clear();
      void withdraw(current);
      setProblem("editor");
      return;
    }
    let timeout: number | undefined;
    try {
      const deadline = new Promise<never>((_, reject) => {
        timeout = window.setTimeout(() => reject(new Error()), Math.max(1, current.expiresAtMs + 1000 - Date.now()));
      });
      const result = await Promise.race([applyVersion(target, current, redoAccepted), deadline]);
      if (!live()) return;
      if (!lease.held()) throw new Error();
      setReceipt(result);
    } catch {
      // The receipt may have been lost after the SQLite commit.
      if (live()) setUnknown(current.operationId);
    } finally {
      window.clearTimeout(timeout);
      try {
        if (live()) {
          clear();
          setPage(undefined);
          if (lease.held() && !protectedContent(current)) {
            publishNotesChange(current.noteId);
            if (buffers.getState().documents[current.noteId]) void buffers.getState().refresh(current.noteId);
          }
        }
      } finally {
        lease.release();
      }
    }
  }

  async function act(action: Action, selection?: { side: "undo" | "redo"; index: number }) {
    if (!live() || busy.current) return;
    if (selection && (action !== "preview" || !target.retained || view?.status !== "source" || draft !== view.before)) return;
    if (action === "preview" && !selection && (!noteBody(draft) || draft === view?.before)) {
      setProblem("invalid");
      input.current?.focus();
      return;
    }
    if ((action === "preview" || action === "commit") && view && view.expiresAtMs <= Date.now()) {
      void withdraw(view);
      clear();
      setProblem("expired");
      return;
    }
    const observed = editorGeneration();
    const reads = action === "update" || action === "undo" || action === "redo";
    if (reads && (!consent || !selected || (action === "undo" && !canUndo(selected))
      || (action === "redo" && (!target.timeline || !canRedo(selected))))) return;
    if (action === "commit" && (!reviewed || view?.status !== "review")) return;
    if ((reads || action === "preview" || action === "commit") && (observed === null
      || (!reads && (!view || prior.current?.view !== view || prior.current.observed !== observed
        || protectedContent(view))))) {
      if (view) void withdraw(view);
      clear();
      setProblem("editor");
      return;
    }
    busy.current = action;
    setPending(action);
    setProblem(undefined);
    try {
      if (action === "history" || action === "next") {
        const result = await noteVersions(target, action === "next" ? page?.items.at(-1)?.versionId : undefined);
        if (!live()) return;
        clear();
        setPage(result);
        setUnknown(undefined);
        setReceipt(undefined);
      } else if (action === "discard" && view) {
        clear();
        await dismissVersion(target, view.review, view);
      } else if (action === "commit" && view && observed !== null) {
        await submit(view, observed);
      } else if ((reads || action === "preview") && observed !== null) {
        const result = reads && selected ? await openVersion(target, selected, action)
          : selection && view ? await previewRetained(target, view, selection.side, selection.index)
          : view ? await previewVersion(target, view, draft) : undefined;
        if (!result) throw new Error();
        if (!live() || observed !== editorGeneration() || protectedContent(result)
          || (action === "preview" && prior.current?.view !== view)) {
          void withdraw(result);
          if (live()) { clear(); setProblem("editor"); }
          return;
        }
        clear();
        prior.current = { view: result, observed };
        setView(result);
        setDraft(result.status === "source" ? result.before : "");
      }
    } catch {
      if (live()) {
        if (view) void withdraw(view);
        clear();
        setProblem("failed");
      }
    } finally {
      busy.current = undefined;
      if (live()) setPending(undefined);
    }
  }

  const leave = () => {
    if (busy.current === "commit") return;
    alive.current = false;
    close();
  };

  return (
    <Modal title={t(target.timeline ? "orchestration.noteTimelineOpen"
      : target.multiple ? "orchestration.noteHistoryOpen" : "orchestration.noteVersionOpen")}
      testId="fleet-note-version-modal" returnFocus={target.opener}
      initialFocus='[data-testid="fleet-note-version-history"]' onCancel={leave}
      closeLabel={target.timeline ? undefined : t("orchestration.noteOwnerClose")}
      footer={<div className="flex flex-wrap gap-2">
        <Button data-testid="fleet-note-version-close" ref={cancel} disabled={pending === "commit"} onClick={leave}>
          {t("orchestration.noteOwnerClose")}
        </Button>
        {view ? <>
          <Button data-testid="fleet-note-version-back" busy={pending === "discard"} disabled={!!pending}
            onClick={() => void act("discard")}>{t("orchestration.noteOwnerBack")}</Button>
          {view.status === "source" ? (
            <Button variant="primary" data-testid="fleet-note-version-preview" disabled={!!pending}
              busy={pending === "preview"} onClick={() => void act("preview")}>{t("orchestration.noteVersionPreview")}</Button>
          ) : (
            <Button variant={discardsCopies ? "danger" : "primary"} data-testid="fleet-note-version-apply" disabled={!!pending || !reviewed}
              busy={pending === "commit"} onClick={() => void act("commit")}>
              {t(view.mode === "redo" ? "orchestration.noteTimelineApply"
                : view.mode === "undo" ? "orchestration.noteVersionRestore" : "orchestration.noteVersionSave")}
            </Button>
          )}
        </> : <>
          <Button data-testid="fleet-note-version-history" disabled={!!pending}
            busy={pending === "history"} onClick={() => void act("history")}>{t("orchestration.noteOwnerHistory")}</Button>
          {page?.more && <Button data-testid="fleet-note-version-next" disabled={!!pending}
            busy={pending === "next"} onClick={() => void act("next")}>{t("orchestration.noteOwnerNext")}</Button>}
          {page && <>
            <Button data-testid="fleet-note-version-edit" disabled={!!pending || !consent || !selected}
              busy={pending === "update"} onClick={() => void act("update")}>{t("orchestration.noteVersionEdit")}</Button>
            <Button data-testid="fleet-note-version-undo" disabled={!!pending || !consent || !selected || !canUndo(selected)}
              busy={pending === "undo"} onClick={() => void act("undo")}>{t("orchestration.noteVersionUndo")}</Button>
            {target.timeline && <Button data-testid="fleet-note-timeline-redo" disabled={!!pending || !consent || !selected || !canRedo(selected)}
              busy={pending === "redo"} onClick={() => void act("redo")}>{t("orchestration.noteTimelineRedo")}</Button>}
          </>}
        </>}
      </div>}>
      <div className="space-y-3 break-words text-xs leading-relaxed">
        <p data-testid="fleet-note-version-scope">{t("orchestration.noteVersionScope")}</p>
        <p data-testid="fleet-note-version-limits">
          {t(target.timeline ? "orchestration.noteTimelineLimits"
            : target.multiple ? "orchestration.noteHistoryLimits" : "orchestration.noteVersionLimits")}
        </p>
        {target.multiple && <p data-testid="fleet-note-history-boundary" className="text-ui-warning">
          {t(target.timeline ? "orchestration.noteTimelineBoundary" : "orchestration.noteHistoryBoundary")}
        </p>}
        {hasTimeline && !target.timeline && <p data-testid="fleet-note-timeline-hint">{t("orchestration.noteTimelineHint")}</p>}
        {target.timeline && pending === "commit" && <p role="status" data-testid="fleet-note-timeline-busy">
          {t("orchestration.noteTimelineBusy")}
        </p>}
        {problem && <p data-testid="fleet-note-version-error" id={uid} role="alert">{t(failures[problem])}</p>}
        {unknown && <p data-testid="fleet-note-version-unknown" role="alert" className="break-all select-text">
          {t("orchestration.noteOwnerUncertain", { op: unknown })}</p>}
        {receipt && <p data-testid="fleet-note-version-receipt" role="status" className="break-all select-text">
          {receipt.selected && <span className="block" data-testid="fleet-note-retained-receipt">
            {t("orchestration.noteRetainedReceipt", { id: receipt.selected.entry.versionId })}
          </span>}
          {receipt.retention?.redo
            ? t("orchestration.noteTimelineReceipt", {
              action: t(kinds[receipt.mode]), op: receipt.operationId, time: time(receipt.authorizedAtMs),
              count: receipt.retention.nextCount, bytes: receipt.retention.nextBytes,
              redo: receipt.retention.redo.nextCount, forward: receipt.retention.redo.nextBytes,
            })
            : receipt.retention ? t(receipt.status === "updated" ? "orchestration.noteHistoryUpdatedReceipt" : "orchestration.noteHistoryUndoReceipt",
              { op: receipt.operationId, time: time(receipt.authorizedAtMs),
                count: receipt.retention.nextCount, bytes: receipt.retention.nextBytes })
            : t(receipt.status === "updated" ? "orchestration.noteVersionUpdatedReceipt" : "orchestration.noteVersionRestoredReceipt",
              { op: receipt.operationId, time: time(receipt.authorizedAtMs) })}
        </p>}
        {!view && page && <>
          <p>{t(target.multiple ? "orchestration.noteHistoryRows" : "orchestration.noteVersionRows")}</p>
          {!page.items.length ? <p role="status" data-testid="fleet-note-version-empty">{t("orchestration.noteOwnerEmpty")}</p> : <>
            <ul data-testid="fleet-note-version-rows" className="space-y-2 break-all select-text">
              {page.items.map((row) => <li key={row.versionId}>
                {time(row.authorizedAtMs)} · {t(kinds[row.kind])} · {t(states[row.state])} · {row.versionId}
                {row.state === "reviewable" && row.undoDepth !== undefined &&
                  <p>{t("orchestration.noteHistoryAvailable", { count: row.undoDepth })}</p>}
                {row.state === "reviewable" && row.redoDepth !== undefined &&
                  <p>{t("orchestration.noteTimelineAvailable", { count: row.redoDepth })}</p>}
              </li>)}
            </ul>
            <label className="block">{t("orchestration.noteVersionChoice")}
              <select className="taomni-input w-full" ref={picker} value={choice} disabled={!!pending}
                data-testid="fleet-note-version-choice" onChange={(e) => { setChoice(e.target.value); setConsent(false); }}>
                <option value="">{t("orchestration.noteVersionPlaceholder")}</option>
                {page.items.filter((row) => row.state === "reviewable").map((row) =>
                  <option key={row.versionId} value={row.versionId}>{t(kinds[row.kind])} · {row.versionId}</option>)}
              </select>
            </label>
          </>}
        </>}
        {selected && !view && selected.undoDepth !== undefined &&
          <p data-testid="fleet-note-history-depth" role="status">{t("orchestration.noteHistoryAvailable", { count: selected.undoDepth })}</p>}
        {selected && !view && selected.redoDepth !== undefined &&
          <p data-testid="fleet-note-timeline-depth" role="status">{t("orchestration.noteTimelineAvailable", { count: selected.redoDepth })}</p>}
        {selected && !view && <label className="flex min-h-6 items-start gap-2">
          <input data-testid="fleet-note-version-read" className="taomni-checkbox" type="checkbox"
            checked={consent} disabled={!!pending} onChange={(e) => setConsent(e.target.checked)} />
          {t(target.timeline ? "orchestration.noteTimelineRead" : "orchestration.noteVersionRead")}
        </label>}
        {view && <>
          <div className="select-text space-y-2" data-testid="fleet-note-version-original">
            <p className="break-all">{t("orchestration.noteVersionIdentity", {
              title: view.title, version: view.versionId, root: view.createdBy, expires: time(view.expiresAtMs),
            })}</p>
            <p>{t("orchestration.noteVersionBefore")}</p>
            <p className="whitespace-pre-wrap break-words">{view.before}</p>
          </div>
          {view.retention && <NoteRetentionReview retention={view.retention} mode={view.mode} time={time}
            pending={!!pending} edited={draft !== view.before}
            onPreview={target.retained && view.status === "source"
              ? (side, index) => void act("preview", { side, index }) : undefined} />}
          {view.selected && <p className="break-all select-text" data-testid="fleet-note-retained-selected">
            {t(view.selected.side === "undo" ? "orchestration.noteRetainedFromUndo" : "orchestration.noteRetainedFromRedo",
              { position: view.selected.index + 1, id: view.selected.entry.versionId })}
          </p>}
          {view.status === "source" ? (
            <label className="block">{t("orchestration.noteVersionDraft")}
              <textarea className="taomni-input w-full resize-y" data-testid="fleet-note-version-body"
                rows={6} ref={input} value={draft} disabled={!!pending} autoComplete="off" spellCheck={false}
                aria-invalid={problem === "invalid"} aria-describedby={problem === "invalid" ? uid : undefined}
                onChange={(e) => { setDraft(e.target.value); setProblem(undefined); }}
                onKeyDown={(e) => {
                  if (e.key !== "Enter" || e.ctrlKey === e.metaKey || e.shiftKey || e.altKey || e.repeat
                    || e.nativeEvent.isComposing || e.nativeEvent.keyCode === 229) return;
                  e.preventDefault();
                  void act("preview");
                }} />
            </label>
          ) : <>
            <div className="space-y-2 select-text" data-testid="fleet-note-version-proposed">
              <p className="break-all">{t(view.mode === "redo" ? "orchestration.noteTimelineRestoring"
                : view.mode === "undo" ? "orchestration.noteVersionRestoring" : "orchestration.noteVersionSaving",
                { op: view.operationId })}</p>
              <p className="whitespace-pre-wrap break-words">{view.after}</p>
            </div>
            <label className="flex min-h-6 items-start gap-2">
              <input data-testid="fleet-note-version-public" className="taomni-checkbox" type="checkbox"
                checked={consent} disabled={!!pending} onChange={(e) => setConsent(e.target.checked)} />
              {t("orchestration.noteVersionConsent")}
            </label>
            <label className="flex min-h-6 items-start gap-2">
              <input data-testid="fleet-note-version-backup" className="taomni-checkbox" type="checkbox"
                checked={historyAccepted} disabled={!!pending} onChange={(e) => setHistoryAccepted(e.target.checked)} />
              {t(target.timeline ? "orchestration.noteTimelineHistoryConsent"
                : view.retention ? view.mode === "undo" ? "orchestration.noteHistoryUndoConsent" : "orchestration.noteHistoryKeepConsent"
                : view.mode === "undo" ? "orchestration.noteVersionUndoBackup" : "orchestration.noteVersionBackup")}
            </label>
            {target.timeline && <label className="flex min-h-6 items-start gap-2">
              <input data-testid="fleet-note-timeline-consent" className="taomni-checkbox" type="checkbox"
                checked={redoAccepted} disabled={!!pending} onChange={(e) => setRedoAccepted(e.target.checked)} />
              {t(view.mode === "update" && view.hasNext
                ? "orchestration.noteTimelineForkConsent" : "orchestration.noteTimelineConsent")}
            </label>}
          </>}
        </>}
      </div>
    </Modal>
  );
}
