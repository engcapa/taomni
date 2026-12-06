import { MAX_OFFICE_BYTES } from "../../../crates/taomni-plugin-api/frontend/taofficeLimits.ts";
import { WorkspaceFileSlot } from "../../../crates/taomni-plugin-api/frontend/ui/WorkspaceFileSlot.js";
import { parseDrawio } from "../../../crates/taomni-plugin-api/frontend/drawio/drawioCodec";
import { useDocumentDraft } from "../../../crates/taomni-plugin-api/frontend/documentDraft.js";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { DocumentSaveConflict } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentSaveConflict.jsx";
import { DrawioSaveAs } from "./DrawioSaveAs.jsx";
import { encodeDrawio } from "./drawioFormat.js";
import { useDrawioCanvas } from "./useDrawioCanvas.js";
import editorStyles from "./drawioEditor.css?inline";
import visioStyles from "./visio.css?inline";

const { useEffect, useMemo, useRef, useState } = globalThis.__taomniHost.React;

function DrawioWorkspace({ xml, source, label, locale, active }) {
  const base = useRef(null);
  const activePane = useRef(active);
  activePane.current = active;
  const [canvasDocument, setCanvasDocument] = useState({ xml, locale });
  const [loaded, setLoaded] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [copy, setCopy] = useState(null);
  const [conflict, setConflict] = useState(null);
  const inFlight = useRef(false);
  const canWrite = Boolean(!source.readOnly && source.saveCopy);
  const input = useMemo(() => ({
    name: source.name, ...canvasDocument, writable: canWrite,
    canvasLabel: canvasDocument.locale === "zh-CN" ? "draw.io 图形编辑器" : "draw.io diagram editor",
  }), [source.name, canvasDocument, canWrite]);

  const draft = useDocumentDraft(source, (edits) => encodeDrawio(edits.get("document") ?? xml), {
    historyLimit: 0, concurrentEdits: true,
    onSaveConflict(focus, closing) {
      const frame = canvas.frame.current;
      const { activeElement, body } = frame.ownerDocument;
      const fromClose = closing?.handOffConflict();
      if (fromClose) source.revealSaveConflict?.();
      const canFocus = activePane.current && (activeElement === focus || activeElement === body);
      const opener = focus?.isConnected && focus !== body ? focus : frame;
      setConflict({ returnFocus: fromClose ? frame : canFocus ? opener : null });
    },
  });

  function update(snapshot) {
    if (canWrite && typeof snapshot === "string") draft.edit("document", snapshot, base.current);
  }

  const canvas = useDrawioCanvas({
    input,
    onEvent(event) {
      if (event.type === "loaded") {
        if (base.current === null) base.current = event.xml;
        setLoaded(true);
      }
      if (event.type === "change") {
        update(event.xml);
        setNotice("");
      }
      if (event.type === "command" && canWrite) {
        if (event.action === "save") void save();
        if (event.action === "saveCopy") showCopy("drawio");
        if (event.action === "export" && ["drawio", "vsdx", "svg"].includes(event.format)) showCopy(event.format);
      }
    },
    onError(failure) { setError(failure.message); },
  });

  function restartCanvas(snapshot, nextLocale) {
    setLoaded(false);
    setError("");
    setCanvasDocument({ xml: snapshot, locale: nextLocale });
  }

  useEffect(() => {
    if (input.locale === locale || !loaded || draft.dirty || draft.saving || copy || inFlight.current) return;
    const frame = canvas.frame.current;
    const expected = draft.edits.get("document") ?? base.current ?? xml;
    let active = true;
    // Stop pointer and keyboard input while the frame commits any in-progress label edit.
    frame.inert = true;
    void canvas.read("snapshot").then(({ xml: snapshot }) => {
      if (!active || inFlight.current) return;
      if (snapshot !== expected && canWrite) {
        update(snapshot);
        return;
      }
      restartCanvas(snapshot, locale);
    }).catch((failure) => {
      if (active && failure.name !== "AbortError") setError(failure.message ?? String(failure));
    }).finally(() => {
      if (active) frame.inert = false;
    });
    return () => {
      active = false;
      frame.inert = false;
    };
  }, [input, locale, loaded, draft.dirty, draft.saving, draft.revision, draft.edits, copy, canWrite, xml]);

  async function flush() {
    const { xml: snapshot } = await canvas.read("snapshot");
    update(snapshot);
    return snapshot === base.current ? xml : snapshot;
  }

  async function save() {
    if (!loaded || inFlight.current || copy || !canWrite) return;
    inFlight.current = true;
    setError("");
    setNotice("");
    try {
      const { xml: snapshot } = await canvas.read("snapshot");
      update(snapshot);
      if (await draft.save({ allowUnedited: !source.saveOriginal })) {
        setConflict(null);
        canvas.send({ type: "saved", xml: snapshot });
        setNotice(source.saveOriginal ? label("已保存。", "Saved.") : "");
      }
    } catch (failure) {
      if (failure.name !== "AbortError") setError(failure.message ?? String(failure));
    } finally {
      inFlight.current = false;
    }
  }

  function showCopy(format, origin = canvas.frame.current) {
    if (loaded && canWrite && !inFlight.current) setCopy({ format, origin });
  }

  function closeCopy() {
    const origin = copy?.origin;
    const frame = canvas.frame.current;
    setCopy(null);
    if (!origin || origin === frame) return;
    const doc = origin.ownerDocument;
    const view = doc.defaultView;
    // WebKit restores the previously focused canvas when its native picker
    // returns. Allow this pending focus change to settle after the app dialog.
    view.requestAnimationFrame(() => view.requestAnimationFrame(() => {
      if (origin.isConnected && (doc.activeElement === doc.body || doc.activeElement === frame)
        && !origin.closest("[hidden], [inert]") && !doc.querySelector("dialog[open]")) {
        origin.focus({ preventScroll: true });
      }
    }));
  }

  return <>
    {!canWrite && <WorkspaceFileSlot />}
    {canWrite && <div className="taoffice-drawio-toolbar taoffice-drawio-file-actions" role="group" aria-label={label("图形文件操作", "Diagram file actions")}
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing || event.key.toLowerCase() !== "s" || event.altKey
          || !(source.platform === "macos" ? event.metaKey : event.ctrlKey)) return;
        event.preventDefault();
        if (event.repeat) return;
        if (event.shiftKey) showCopy("drawio", event.target);
        else void save();
      }}>
      <WorkspaceFileSlot openOnly />
      <Button variant="primary" busy={draft.saving} disabled={!loaded} data-testid="taoffice-drawio-save"
        onClick={() => void save()}>{source.saveOriginal ? label("保存", "Save") : label("保存副本…", "Save copy…")}</Button>
      <Button disabled={!loaded || draft.saving} data-testid="taoffice-drawio-save-as"
        onClick={(event) => showCopy("drawio", event.currentTarget)}>{label("另存为…", "Save as…")}</Button>
      {source.openRecovery && <Button onClick={source.openRecovery} disabled={draft.saving}>{label("版本历史…", "Version history…")}</Button>}
      {source.openDrafts && <Button onClick={source.openDrafts} disabled={draft.saving}>{label("草稿…", "Drafts…")}</Button>}
    </div>}
    {!loaded && !error && <p role="status" className="taoffice-visio-status">
      {label("正在加载图形编辑器…", "Loading diagram editor…")}
    </p>}
    {draft.dirty && input.locale !== locale &&
      <p role="status" className="taoffice-visio-status" data-testid="taoffice-drawio-language-pending">
        {label("保存或撤销当前更改后，编辑器将切换语言。", "The editor language will update after you save or undo your changes.")}
      </p>}
    {(error || draft.error || draft.draftError) && <div className="taoffice-drawio-toolbar">
      <p role="alert">{error || draft.error || draft.draftError}</p>
      {!loaded && <Button onClick={() => {
        restartCanvas(draft.edits.get("document") ?? xml, draft.dirty ? input.locale : locale);
      }}>{label("重试", "Retry")}</Button>}
    </div>}
    {conflict && (active && conflict.returnFocus
      ? <DocumentSaveConflict label={label} source={source} returnFocus={conflict.returnFocus}
          saveCopy={() => draft.save({ copy: true, keepError: true })} onDismiss={() => setConflict(null)} />
      : <Button data-testid="taoffice-drawio-resolve-conflict"
          onClick={() => setConflict({ returnFocus: canvas.frame.current })}>
          {label("处理保存冲突…", "Resolve save conflict…")}
        </Button>)}
    {(notice || draft.output) && <p className="taoffice-visio-status" data-testid="taoffice-drawio-saved" role="status">
      {notice || label("已保存 draw.io 副本。", "Saved draw.io copy.") + " " + draft.output}
    </p>}
    {copy && <DrawioSaveAs request={copy} source={source} label={label}
      snapshot={flush} readSvg={async () => (await canvas.read("svg")).svg}
      onClose={closeCopy} onSaved={(path, adjustment) => {
        setError("");
        setNotice(label("已另存。", "Saved as.") + " " + path + (adjustment ? " " + adjustment : ""));
        closeCopy();
      }} />}
    <div className="taoffice-drawio-workspace" data-testid="taoffice-drawio-editor" data-ready={loaded} data-dirty={draft.dirty}>
      <iframe ref={canvas.frame} title={input.canvasLabel} sandbox="allow-scripts"
        className="taoffice-drawio-canvas" data-testid="taoffice-drawio-canvas" />
    </div>
  </>;
}

export function DrawioEditor({ source, label, locale, active = true }) {
  const [result, setResult] = useState(null);
  const [attempt, retry] = useState(0);
  useEffect(() => {
    let disposed = false;
    source.read().then(async (blob) => {
      if (blob.size > MAX_OFFICE_BYTES) throw new Error("File exceeds 512 MiB.");
      const xml = await blob.text();
      parseDrawio(xml, MAX_OFFICE_BYTES);
      if (!disposed) setResult({ source, attempt, xml });
    }).catch(() => {
      if (!disposed) setResult({ source, attempt, error: true });
    });
    return () => { disposed = true; };
  }, [source, attempt]);

  return <section className="taoffice-visio taoffice-drawio" aria-label={source.name} data-testid="taoffice-visio">
    <style>{visioStyles + editorStyles}</style>
    {result?.source !== source || result.attempt !== attempt
      ? <p role="status" className="taoffice-visio-status">{label("正在打开 draw.io 图形…", "Opening draw.io diagram…")}</p>
      : result.error ? <div className="taoffice-drawio-toolbar">
        <p role="alert" data-testid="taoffice-visio-error">{label("无法读取 draw.io 图形。请检查文件格式和大小。", "Could not read this draw.io diagram. Check the format and size.")}</p>
        <Button onClick={() => retry((value) => value + 1)}>{label("重试", "Retry")}</Button>
      </div>
      : <DrawioWorkspace xml={result.xml} source={source} label={label} locale={locale} active={active} />}
  </section>;
}
