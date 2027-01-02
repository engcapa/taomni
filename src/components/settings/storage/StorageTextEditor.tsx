import { useCallback, useEffect, useEffectEvent, useMemo, useRef, useState } from "react";
import type { EditorView } from "@codemirror/view";
import { useT } from "../../../lib/i18n";
import { storage, type Revision, type Space, type StorageHealth } from "../../../lib/storage";
import { syncViewDocumentText } from "../../../lib/notepad/cm6/splitSync";
import { useStorageStatus, useStorageProgress } from "../../../stores/storageStatusStore";
import { useStorageModule } from "../../../lib/useStorageModule";
import { taskBytes } from "../../../lib/storageSummary";
import { openSettingsSection } from "../../../lib/settingsNavigation";
import { useNotepadPreferences } from "../../../stores/notepadPreferences";
import { useNotepadStore } from "../../../stores/notepadStore";
import { NotepadCodeMirrorPane } from "../../notepad/NotepadCodeMirrorPane";
import "../../notepad/notepad.css";
import { Button } from "../../ui/Button";
import { Modal } from "../../ui/Modal";
import { storageInput } from "./storageInput";
import { decodeText, EDIT_LIMIT, encodeText } from "./editorText";

type Target = { space: Space; version: Revision | null; history?: boolean };
export type OpenDocument = { target: HTMLElement; path: string } & (
  { cloud: Target; snapshot?: never } | { snapshot: string; cloud?: never }
);
const nothing = () => {};
const empty: never[] = [];

// This pane intentionally has no local document path, backup queue, session
// serializer or recent-files entry. The only commit target is the pinned space.
export function StorageTextEditor({ source, close, health }: {
  source: OpenDocument; health?: StorageHealth; close: (changed: boolean) => void;
}) {
  const t = useT();
  const [spaces, setSpaces] = useState<Space[]>(source.cloud ? [source.cloud.space] : []);
  const [space, setSpace] = useState(source.cloud?.space);
  const [version, setVersion] = useState(source.cloud?.version ?? null);
  const [path, setPath] = useState(source.path);
  const [base, setBase] = useState(() => decodeText(source.snapshot ?? ""));
  const [text, setText] = useState(base.content);
  const [loaded, setLoaded] = useState(!version && !!source.cloud);
  const [task, setTask] = useState("");
  const { status, failed, refresh: refreshStatus } = useStorageStatus();
  const active = status?.active?.task === task ? status.active : null;
  const activity = useStorageModule("files", !!space, space?.id);
  useStorageProgress(!!active);
  const [error, setError] = useState("");
  const [saved, setSaved] = useState(false);
  const [confirm, setConfirm] = useState(false);
  const [insert, setInsert] = useState(true);
  const [bookmarks, setBookmarks] = useState<number[]>([]);
  const [historical, setHistorical] = useState(!!source.cloud?.history);
  const view = useRef<EditorView | null>(null);
  const busy = useRef(false);
  const changed = useRef(false);
  const [remote, setRemote] = useState<"changed" | "loaded" | "multiple" | "deleted" | "">("");
  const changeEpoch = useRef(0);
  const composing = useRef(false);
  const priorHeads = useRef("");
  const report = health ?? (space && status?.health?.[space.id]);
  const generation = report && (!report.error || report.heads.length) ? report.heads.join("/") : "";
  // Re-typing the old bytes once a peer change has arrived is still an
  // intentional edit. Keep the draft pinned until it is saved or discarded.
  const [held, setHeld] = useState(false);
  const dirty = held || text !== base.content;
  const editedSince = useEffectEvent((epoch: number) => dirty || changeEpoch.current !== epoch ||
    composing.current || !!view.current?.composing ||
    (!!view.current && view.current.state.doc.toString() !== base.content));
  const oversize = text.length > EDIT_LIMIT || (text.length > EDIT_LIMIT / 3 && new TextEncoder().encode(encodeText(base, text)).length > EDIT_LIMIT);
  const canSave = loaded && !!space && !!path.trim() && !task && !historical && !oversize && (!version || dirty);
  const prefs = useNotepadPreferences();
  const symbols = useNotepadStore((s) => s.symbols);
  const rendering = useMemo(() => ({
    ...symbols, tabSize: 4, showRuler: prefs.showRuler, rulerCol: prefs.rulerCol,
    eolLabel: base.separators[0] === "\r\n" ? "CRLF" as const : base.separators[0] === "\r" ? "CR" as const : "LF" as const,
  }), [symbols, prefs.showRuler, prefs.rulerCol, base]);
  const lines = useMemo(() => base.content.split("\n"), [base]);
  const describe = useCallback((e: unknown) => {
    const code = String(e);
    if (code === "UNSUPPORTED" || code === "LIMIT_EXCEEDED") return t("centralStorage.textOnly");
    const key = "centralStorage." + code;
    return /^[A-Z_]+$/.test(code) && t(key) !== key ? t(key) : t("centralStorage.error");
  }, [t]);

  useEffect(() => {
    // Delay the first IPC call past React's strict-mode mount replay.
    let live = true;
    const id = crypto.randomUUID();
    const target = source.cloud;
    if (!target?.version) return;
    const initial = target.version;
    const timer = window.setTimeout(() => {
      busy.current = true;
      setTask(id);
      const work = storage.readText(target.space.id, initial, id).then((raw) => {
        if (!live) return;
        const decoded = decodeText(raw);
        setText(decoded.content);
        setBase(decoded);
      });
      void work.then(() => { if (live) setLoaded(true); }, (e) => {
        if (live) setError(describe(e));
      }).finally(() => {
        if (live) { setTask(""); busy.current = false; }
      });
    }, 0);
    return () => { live = false; window.clearTimeout(timer); };
  }, [source]);

  // Save-as also opens outside Settings. Take one snapshot of available
  // destinations and never silently retarget the draft on later updates.
  useEffect(() => {
    if (source.cloud || loaded || failed || !status) return;
    const available = status.spaces.filter((s) => s.available);
    setSpaces(available);
    setSpace(available.find((s) => s.protection === "encrypted") ?? available[0]);
    setLoaded(true);
  }, [source.cloud, loaded, failed, status]);

  useEffect(() => {
    if (!loaded || !version || !space || historical || task || confirm || !generation) return;
    // A status report from before our save cannot describe a new peer edit.
    // Reading that old listing here used to compete with the next keystroke's save.
    if (generation === priorHeads.current && !version.queued) return;
    if (report?.heads.includes(version.id) && !report.conflicts) {
      if (version.queued) setVersion({ ...version, queued: false });
      return;
    }
    if (version.queued && report?.pending) return;
    const epoch = changeEpoch.current;
    let live = true;
    let timer: number;
    const refresh = async () => {
      const data = await storage.list(space.id);
      if (!live || data.offline || busy.current) return;
      const heads = data.heads.filter((v) => v.object === version.object);
      const preserve = (state: "changed" | "deleted" | "multiple") => {
        if (editedSince(epoch)) setHeld(true);
        else if (state === "changed") return false;
        setRemote(state);
        return true;
      };
      if (heads.length > 1) { preserve("multiple"); return; }
      const latest = heads[0];
      if (!latest || latest.deleted) { preserve("deleted"); return; }
      if (latest.id === version.id || latest.queued || preserve("changed")) return;
      const raw = await storage.readText(space.id, latest, crypto.randomUUID());
      if (!live || busy.current) return;
      if (preserve("changed")) return;
      // Verify the live buffer in the same turn as the CM transaction.
      // React's last rendered content can lag IME and native key events.
      const decoded = decodeText(raw);
      syncViewDocumentText(view.current, decoded.content);
      setText(decoded.content);
      setBase(decoded);
      setVersion(latest);
      setPath(latest.path);
      setSaved(false);
      setError("");
      setRemote("loaded");
      changed.current = true;
    };
    const check = () => void refresh().catch((e) => {
      if (!live) return;
      if (String(e) === "STORAGE_BUSY") timer = window.setTimeout(check, 1000);
      else setRemote("changed");
    });
    timer = window.setTimeout(check, 200);
    return () => { live = false; window.clearTimeout(timer); };
  }, [generation, report?.conflicts, report?.pending, version, space, loaded, historical, task, confirm]);

  async function save() {
    if (!canSave || !space || busy.current) return;
    busy.current = true;
    const id = crypto.randomUUID();
    setTask(id);
    setSaved(false);
    setError("");
    // The single editor owns the working copy until close. Its transaction
    // may be newer than the React render that supplied this save handler.
    const raw = encodeText(base, view.current?.state.doc.toString() ?? text);
    try {
      const next = await storage.saveText(space.id, path, raw, version, id);
      priorHeads.current = generation;
      setHeld(false);
      setRemote("");
      setVersion(next);
      setPath(next.path);
      setBase(decodeText(raw));
      changed.current = true;
      setSaved(true);
    } catch (e) {
      changed.current = true; // interrupted saves can leave a durable pending version
      setError(describe(e));
    } finally {
      setTask("");
      busy.current = false;
    }
  }
  function cancel() {
    if (busy.current) return;
    if (confirm) setConfirm(false);
    else if (dirty) setConfirm(true);
    else close(changed.current);
  }
  return <Modal size="complex" title={t("centralStorage.editor")} testId="storage-editor"
    returnFocus={source.target} initialFocus={version ? "[data-testid=storage-editor-close]" : "[data-testid=storage-editor-path]"}
    dismissOnBackdrop={false} onCancel={cancel} footer={confirm ? <>
      <Button data-testid="storage-editor-keep" onClick={() => setConfirm(false)}>{t("centralStorage.keepEditing")}</Button>
      <Button data-testid="storage-editor-discard" variant="danger" onClick={() => close(changed.current)}>{t("centralStorage.dropEdits")}</Button>
    </> : <>
      <Button data-testid="storage-editor-close" disabled={!!task} onClick={cancel}>{t("centralStorage.close")}</Button>
      {active && active.task === task && <Button data-testid="storage-editor-cancel"
        onClick={() => void storage.cancel(active.id).catch((e) => setError(describe(e)))}>{t("centralStorage.cancel")}</Button>}
      {version && loaded && <Button data-testid="storage-editor-copy" disabled={!!task} onClick={() => {
        setRemote(""); setHistorical(false); setVersion(null); setPath(""); setError(""); setSaved(false);
      }}>{t("centralStorage.asNew")}</Button>}
      <Button data-testid="storage-editor-save" variant="primary" disabled={!canSave} onClick={() => void save()}>
        {t(version ? "centralStorage.next" : "centralStorage.upload")}
      </Button>
    </>}>
    <div {...activity} aria-busy={!!task} className="space-y-2 text-ui-small"
      onCompositionStartCapture={() => { composing.current = true; changeEpoch.current++; }}
      onCompositionEndCapture={() => { composing.current = false; }}
      onKeyDownCapture={(event) => {
      if (event.nativeEvent.isComposing || event.keyCode === 229 || confirm) return;
      if ((event.ctrlKey || event.metaKey) && !event.altKey && !event.shiftKey && event.key.toLowerCase() === "s") {
        event.preventDefault(); event.stopPropagation(); void save();
      }
    }}>
      {failed && <p role="alert">{t("centralStorage.statusUnavailable")} <Button onClick={() => void refreshStatus()}>
        {t("centralStorage.refresh")}
      </Button></p>}
      {!source.cloud && !version && !!spaces.length && <label className="flex items-center gap-2">{t("centralStorage.space")}
        <select data-testid="storage-editor-space" className={storageInput} value={space?.id} disabled={!!task || confirm}
          onChange={(e) => setSpace(spaces.find((s) => s.id === e.target.value))}>
          {spaces.map((s) => <option key={s.id} value={s.id}>{t("centralStorage." + s.protection)} · {s.id.slice(0, 8)}</option>)}
        </select>
      </label>}
      {loaded && !space && <Button onClick={() => { close(false); openSettingsSection("central-storage"); }}>{t("centralStorage.setup")}</Button>}
      {space && <p>{t("centralStorage." + space.protection)} · {space.id.slice(0, 8)} {version && " / " + version.id.slice(0, 8)}
        {space.protection === "original" && " · " + t("centralStorage.publicHint")}</p>}
      <label className="flex items-center gap-2">{t("centralStorage.name")}
        <input data-testid="storage-editor-path" className={storageInput} autoComplete="off" spellCheck={false}
          value={path} readOnly={!!version || !!task || confirm} onChange={(e) => setPath(e.target.value)} />
      </label>
      {loaded && space && <div className="flex h-[46vh] min-h-0 flex-col overflow-hidden border border-[var(--taomni-card-border)]">
        <NotepadCodeMirrorPane testId="storage-editor-pane" paneIndex={0} syntaxPath={path}
          content={text} syncExternalContent={false} savedLines={lines} readOnly={historical || confirm || !!task} wrap={prefs.wrap}
          showLineNumbers={prefs.showLineNumbers} fontSizePx={prefs.fontSize} insertMode={insert}
          virtualSpace={false} showChangeHistory={false} symbols={rendering}
          bookmarks={bookmarks} marks={empty} activeMatch={null}
          onChange={(v) => { changeEpoch.current++; setText(v); setSaved(false); setRemote((r) => r === "loaded" ? "" : r); }}
          onCursorMetrics={nothing} onToggleBookmark={(n) => setBookmarks((v) => v.includes(n) ? v.filter((x) => x !== n) : [...v, n])}
          onToggleInsertMode={setInsert} onViewReady={(_, current) => { view.current = current; }} onFocusPane={nothing} />
      </div>}
      <p role="status" data-testid="storage-editor-status">
        {task ? t("centralStorage.busy") : confirm ? t("centralStorage.unsaved") : historical ? t("centralStorage.oldVersion")
          : !dirty && version?.queued ? t("centralStorage.queuedFile")
          : saved ? t("centralStorage.savedText") : dirty ? t("centralStorage.unsaved") : t("centralStorage.editorHint")}
      </p>
      {active && <div className="flex flex-wrap items-center gap-2">
        <span>{t("centralStorage." + active.phase)} · {taskBytes(active)}</span>
        <progress aria-label={t("centralStorage.busy")} max={active.total || 1}
          value={active.total == null ? undefined : active.total === 0 ? 1 : active.done} />
      </div>}
      {remote && <p role="status" data-testid="storage-editor-peer" className={remote === "loaded" ? "text-[var(--taomni-text-muted)]" : "text-ui-warning"}>
        {t("centralStorage.peer_" + remote)}
      </p>}
      {(oversize || error) && <p role="alert" className="select-text text-ui-danger">{oversize ? t("centralStorage.textOnly") : error}</p>}
    </div>
  </Modal>;
}
