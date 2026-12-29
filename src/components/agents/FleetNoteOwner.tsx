import { NotebookPen } from "lucide-react";
import { useId, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { useLocale, useT } from "../../lib/i18n";
import { publishNotesChange, subscribeNotesChanges } from "../../lib/notes/notesChanges";
import {
  applyOwnerNote, discardNote, noteBody, noteHistory, noteTitle, reviewArchive, reviewNewNote,
  type NoteHistory, type NoteOwner, type NoteReview, type OwnerReceipt,
} from "../../lib/orchestration/noteOwner";
import { hasProtectedNoteDraft } from "../../stores/notesContentRecovery";
import { useNotesContentStore as buffers } from "../../stores/notesContentStore";
import { useNotesTaskStore as tasks } from "../../stores/notesTaskStore";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { Button } from "../ui/Button";
import { IconButton } from "../ui/IconButton";
import { Modal } from "../ui/Modal";

interface Target extends NoteOwner {
  epoch: number;
}

function current(target: Target) {
  const s = fleet.getState();
  const v = vault.getState();
  return s.generation === target.generation && s.subscriptionId === target.subscriptionId && !s.loading
    && s.windowLabel === "main" && s.capabilities.includes("notes.ownerWrite") && s.connected
    && target.epoch === v.securityEpoch && v.state === "unlocked" && !v.transitionPending && !v.requiresUnlock;
}

export function FleetNoteOwner() {
  const t = useT();
  const epoch = vault((s) => s.securityEpoch);
  const unlocked = vault((s) => s.state === "unlocked" && !s.transitionPending && !s.requiresUnlock);
  const generation = fleet((s) => s.generation);
  const subscriptionId = fleet((s) => s.subscriptionId);
  const allowed = fleet((s) => s.windowLabel === "main" && s.connected && !s.loading && s.capabilities.includes("notes.ownerWrite"));
  const [open, setOpen] = useState<{ target: Target; opener: HTMLElement }>();
  useLayoutEffect(() => {
    if (open && !current(open.target)) setOpen(undefined);
  }, [open, generation, subscriptionId, allowed, unlocked, epoch]);
  if (!allowed || !generation || !subscriptionId || !unlocked) return null;
  return <>
    <IconButton label={t("orchestration.noteOwnerOpen")} data-testid="fleet-note-owner-open"
      className="taomni-btn px-1.5 py-1" onClick={(e) => setOpen({ opener: e.currentTarget, target: { epoch, generation, subscriptionId } })}>
      <NotebookPen className="size-3.5" />
    </IconButton>
    {open && current(open.target) && <Editor {...open} close={() => setOpen(undefined)} />}
  </>;
}

function protectedNote(view: NoteReview) {
  const id = view.noteId;
  const content = buffers.getState();
  if (content.recoveryError || hasProtectedNoteDraft(id, content.documents)) return true;
  if (!id) return false;
  const task = tasks.getState();
  const doc = content.documents[id];
  return !!doc?.dirty || !!doc?.saving || !!doc?.error || !!task.pending[id]
    || !!task.errors[id] || (!!doc && (doc.title !== view.title || doc.body !== view.body));
}

const reasons = {
  invalid: "orchestration.noteOwnerInvalid", failed: "orchestration.noteOwnerFailed",
  editor: "orchestration.noteOwnerEditor", expired: "orchestration.noteOwnerExpired",
  stale: "orchestration.noteOwnerStale",
} as const;

const stateKeys = {
  created: "orchestration.noteOwnerActive", archived: "orchestration.noteOwnerArchived",
  changed: "orchestration.noteOwnerChanged", unverified: "orchestration.noteOwnerUnverified",
} as const;

function Editor({ target, opener, close }: { target: Target; opener: HTMLElement; close: () => void }) {
  const t = useT();
  const { locale } = useLocale();
  const uid = useId();
  const [draft, setDraft] = useState({ title: "", body: "" });
  const [view, setView] = useState<NoteReview>();
  const [page, setPage] = useState<NoteHistory>();
  const [selected, setSelected] = useState("");
  const [checked, setChecked] = useState(false);
  const [receipt, setReceipt] = useState<OwnerReceipt>();
  const [uncertain, setUncertain] = useState("");
  const [problem, setProblem] = useState<keyof typeof reasons>();
  const [progress, setProgress] = useState("");
  const alive = useRef(true);
  const busy = useRef("");
  const selection = useRef<NoteReview | undefined>(undefined);
  const cancel = useRef<HTMLButtonElement>(null);
  const title = useRef<HTMLInputElement>(null);
  const body = useRef<HTMLTextAreaElement>(null);
  const picker = useRef<HTMLSelectElement>(null);
  const live = () => alive.current && current(target);
  const entry = page?.items.find((item) => item.operationId === selected && item.state === "created");
  const creating = !view && !page && !receipt && !uncertain;
  const date = (n: number) => new Date(n).toLocaleString(locale);
  const badTitle = problem === "invalid" && !noteTitle(draft.title);
  const badBody = problem === "invalid" && !noteBody(draft.body);

  const withdraw = (p: NoteReview) => discardNote(target, p.review).catch(() => undefined);
  function reset() {
    setProblem(undefined);
    setChecked(false);
    setSelected("");
    setView(undefined);
    setPage(undefined);
    setReceipt(undefined);
    selection.current = undefined;
  }
  function leave() {
    if (busy.current === "apply") return;
    alive.current = false;
    close();
  }
  useLayoutEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      if (selection.current && busy.current !== "apply") void withdraw(selection.current);
    };
  }, [target]);

  useLayoutEffect(() => {
    if (progress) return;
    if (view || receipt || uncertain) cancel.current?.focus();
    else if (page) (picker.current ?? cancel.current)?.focus();
    else (badBody && !badTitle ? body : title).current?.focus();
  }, [view, receipt, page, uncertain, progress, problem]);

  // A draft or pending edit has its own owner and lifetime. Never save,
  // clear or reload it to make the separate archive operation eligible.
  useLayoutEffect(() => {
    if (!view) return;
    const refuse = (reason: keyof typeof reasons) => {
      if (!live() || selection.current !== view || busy.current === "apply") return;
      selection.current = undefined;
      void withdraw(view);
      setView(undefined);
      setChecked(false);
      setProblem(reason);
    };
    const guard = () => { if (protectedNote(view)) refuse("editor"); };
    guard();
    const stopBuffers = buffers.subscribe(guard);
    const stopTasks = tasks.subscribe(guard);
    const stopNotes = subscribeNotesChanges(() => refuse("stale"));
    window.addEventListener("storage", guard);
    const timer = window.setTimeout(() => refuse("expired"), Math.max(0, view.expiresAtMs - Date.now()));
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("storage", guard);
      stopBuffers();
      stopTasks();
      stopNotes();
    };
  }, [view, target]);

  async function act(action: "history" | "next" | "review" | "read" | "apply" | "back") {
    if (!live() || busy.current) return;
    if (action === "review" && (!noteTitle(draft.title) || !noteBody(draft.body))) {
      setProblem("invalid");
      (noteTitle(draft.title) ? body : title).current?.focus();
      return;
    }
    if (action === "read" && (!checked || !entry)) return;
    if (action === "apply" && (!checked || !view)) return;
    busy.current = action;
    setProgress(action);
    setProblem(undefined);
    setChecked(false);
    try {
      if (action === "history" || action === "next") {
        const next = await noteHistory(target, action === "next" ? page?.items.at(-1) : undefined);
        if (!live()) return;
        reset();
        setUncertain("");
        setPage(next);
      } else if (action === "review" || action === "read") {
        const result = action === "read" && entry ? await reviewArchive(target, entry) : await reviewNewNote(target, draft);
        if (!live() || protectedNote(result)) {
          void withdraw(result);
          if (live()) setProblem("editor");
          return;
        }
        selection.current = result;
        setView(result);
      } else if (action === "back" && view) {
        selection.current = undefined;
        setView(undefined);
        await discardNote(target, view.review);
      } else if (action === "apply" && view) {
        if (selection.current !== view || protectedNote(view) || view.expiresAtMs <= Date.now()) {
          selection.current = undefined;
          void withdraw(view);
          setView(undefined);
          setProblem(view.expiresAtMs <= Date.now() ? "expired" : "editor");
          return;
        }
        const result = await applyOwnerNote(target, view);
        if (!live()) return;
        reset();
        if (result.status === "created") setDraft({ title: "", body: "" });
        setReceipt(result);
        publishNotesChange(result.noteId);
      }
    } catch {
      if (!live()) return;
      if (action === "apply" && view) {
        reset();
        setUncertain(view.operationId);
        if (view.kind === "create") setDraft({ title: "", body: "" });
      } else setProblem("failed");
    } finally {
      busy.current = "";
      if (live()) setProgress("");
    }
  }

  const key = (event: KeyboardEvent<HTMLInputElement | HTMLTextAreaElement>) => {
    if (event.nativeEvent.isComposing || event.keyCode === 229 || event.repeat || event.altKey
      || event.shiftKey || event.key !== "Enter") return;
    if (event.currentTarget === body.current && !event.ctrlKey && !event.metaKey) return;
    event.preventDefault();
    void act("review");
  };

  return <Modal title={t("orchestration.noteOwnerOpen")} testId="fleet-note-owner-modal" returnFocus={opener}
    initialFocus='[data-testid="fleet-note-owner-title"]' onCancel={leave} closeLabel={t("orchestration.noteOwnerClose")}
    footer={<div className="flex flex-wrap gap-2">
      <Button ref={cancel} data-testid="fleet-note-owner-cancel" disabled={progress === "apply"} onClick={leave}>
        {t("orchestration.noteOwnerClose")}
      </Button>
      {view ? <>
        <Button data-testid="fleet-note-owner-back" busy={progress === "back"} disabled={!!progress} onClick={() => void act("back")}>
          {t("orchestration.noteOwnerBack")}
        </Button>
        <Button data-testid="fleet-note-owner-confirm" variant="primary" disabled={!!progress || !checked} busy={progress === "apply"}
          onClick={() => void act("apply")}>{t(view.kind === "create" ? "orchestration.noteOwnerSave" : "orchestration.noteOwnerArchive")}</Button>
      </> : <>
        <Button data-testid="fleet-note-owner-history" busy={progress === "history"} disabled={!!progress} onClick={() => void act("history")}>
          {t("orchestration.noteOwnerHistory")}
        </Button>
        {creating ? <Button variant="primary" data-testid="fleet-note-owner-review" busy={progress === "review"}
          disabled={!!progress} onClick={() => void act("review")}>{t("orchestration.noteOwnerReview")}</Button>
          : !uncertain && <Button data-testid="fleet-note-owner-new" disabled={!!progress} onClick={reset}>{t("orchestration.noteOwnerNew")}</Button>}
        {page?.more && <Button data-testid="fleet-note-owner-next" disabled={!!progress} busy={progress === "next"}
          onClick={() => void act("next")}>{t("orchestration.noteOwnerNext")}</Button>}
        {page && <Button data-testid="fleet-note-owner-read" variant="primary" disabled={!!progress || !checked || !entry}
          busy={progress === "read"} onClick={() => void act("read")}>{t("orchestration.noteOwnerRead")}</Button>}
      </>}
    </div>}>
    <div className="space-y-3 break-words text-xs">
      <p data-testid="fleet-note-owner-scope">{t("orchestration.noteOwnerScope")}</p>
      {problem && <p role="alert" id={uid} data-testid="fleet-note-owner-error">{t(reasons[problem])}</p>}
      {uncertain && <p role="alert" data-testid="fleet-note-owner-uncertain">{t("orchestration.noteOwnerUncertain", { op: uncertain })}</p>}
      {creating && <>
        <label className="block">{t("orchestration.noteOwnerTitle")}
          <input className="taomni-input w-full" autoComplete="off" spellCheck={false} data-testid="fleet-note-owner-title"
            ref={title} value={draft.title} disabled={!!progress} onKeyDown={key} aria-invalid={badTitle}
            aria-describedby={badTitle ? uid : undefined} onChange={(e) => setDraft({ ...draft, title: e.target.value })} />
        </label>
        <label className="block">{t("orchestration.noteOwnerBody")}
          <textarea rows={6} className="taomni-input w-full resize-y" autoComplete="off" spellCheck={false} data-testid="fleet-note-owner-body"
            ref={body} value={draft.body} disabled={!!progress} onKeyDown={key} aria-invalid={badBody}
            aria-describedby={badBody ? uid : undefined} onChange={(e) => setDraft({ ...draft, body: e.target.value })} />
        </label>
        <p>{t("orchestration.noteOwnerLimits")}</p>
      </>}
      {page && !view && <>
        <p>{t("orchestration.noteOwnerHistoryHint")}</p>
        {!page.items.length ? <p role="status" data-testid="fleet-note-owner-empty">{t("orchestration.noteOwnerEmpty")}</p> : <>
          <ul className="space-y-2 select-text" data-testid="fleet-note-owner-rows">{page.items.map((row) =>
            <li key={row.operationId} className="break-all">
              {date(row.authorizedAtMs)} · {row.operationId} · {t(stateKeys[row.state])}
              {row.operationId !== row.createdBy && <> {t("orchestration.noteOwnerSource", { op: row.createdBy })}</>}
            </li>)}</ul>
          <label className="block">{t("orchestration.noteOwnerChoice")}
            <select className="taomni-input w-full" ref={picker} value={selected} disabled={!!progress}
              data-testid="fleet-note-owner-choice" onChange={(e) => { setSelected(e.target.value); setChecked(false); setProblem(undefined); }}>
              <option value="">{t("orchestration.noteOwnerPick")}</option>
              {page.items.filter((r) => r.state === "created").map((r) =>
                <option key={r.operationId} value={r.operationId}>{date(r.authorizedAtMs)} · {r.operationId}</option>)}
            </select>
          </label>
        </>}
      </>}
      {view && <div className="select-text space-y-2" data-testid="fleet-note-owner-preview">
        <p>{t(view.kind === "create" ? "orchestration.noteOwnerCreating" : "orchestration.noteOwnerArchiving")}</p>
        {view.originalAtMs && <p>{t("orchestration.noteOwnerOriginal", { op: view.createdBy, date: date(view.originalAtMs) })}</p>}
        <p className="break-all">{t("orchestration.noteOwnerUntil", { op: view.operationId, date: date(view.expiresAtMs) })}</p>
        <p className="whitespace-pre-wrap break-all">{view.title}</p>
        <div className="whitespace-pre-wrap break-all">{view.body}</div>
      </div>}
      {(view || entry) && <label key={view?.review ?? selected} className="flex items-start gap-2">
        <input data-testid="fleet-note-owner-consent" className="taomni-checkbox" type="checkbox" checked={checked}
          disabled={!!progress} onChange={(e) => setChecked(e.target.checked)} />
        {t(!view ? "orchestration.noteOwnerConsentRead" : view.kind === "create"
          ? "orchestration.noteOwnerConsentCreate" : "orchestration.noteOwnerConsentArchive")}
      </label>}
      {receipt && <p role="status" data-testid="fleet-note-owner-receipt" className="select-text break-all">
        {t(receipt.status === "created" ? "orchestration.noteOwnerCreated" : "orchestration.noteOwnerRestorable",
          { op: receipt.operationId, date: date(receipt.authorizedAtMs) })}
      </p>}
    </div>
  </Modal>;
}
