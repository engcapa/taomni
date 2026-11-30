import { DRAWIO_MAX_BYTES } from "../../../crates/taomni-plugin-api/frontend/drawio/drawioCodec";
import { useDocumentDraft } from "../../../crates/taomni-plugin-api/frontend/documentDraft.js";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { useDrawioCanvas } from "./DrawioCanvas.jsx";
import { DrawioProperties } from "./DrawioProperties.jsx";
import { drawioObjects, mergeDrawioEdit, openDrawio, projectDrawioPage, saveDrawio } from "./drawioEditing.js";
import editorStyles from "./drawioEditor.css?inline";
import visioStyles from "./visio.css?inline";

const { useEffect, useMemo, useRef, useState } = globalThis.__taomniHost.React;

function DrawioWorkspace({ diagram, source, label }) {
  const maxPageSize = Math.max(...diagram.pages.map((page) => page.xml.length));
  const historyLimit = Math.max(4, Math.min(64, Math.floor(32 * 1024 * 1024 / Math.max(1, maxPageSize))));
  const draft = useDocumentDraft(source, (edits) => saveDrawio(diagram, edits), { historyLimit, concurrentEdits: true });
  const [index, setIndex] = useState(0);
  const [sync, synchronize] = useState(0);
  const [loaded, setLoaded] = useState(false);
  const [selection, setSelection] = useState(null);
  const [missingImages, setMissingImages] = useState(0);
  const [error, setError] = useState("");
  const page = diagram.pages[index];
  const xml = draft.edits.get(page.id) ?? page.xml;
  const currentXml = useRef(xml);
  currentXml.current = xml;
  const objects = useMemo(() => drawioObjects(xml), [xml]);
  const writable = Boolean(source.saveCopy && !source.readOnly);

  function reload() {
    setLoaded(false);
    synchronize((value) => value + 1);
  }

  const canvas = useDrawioCanvas({
    writable,
    stateKey: page.id + ":" + sync,
    getPage() {
      const projected = projectDrawioPage(currentXml.current);
      setMissingImages(projected.missingImages);
      return { xml: projected.xml, selected: selection?.id ?? "" };
    },
    onEvent(event) {
      if (event.type === "selection") setSelection(event.selection);
      if (event.type === "loaded") setLoaded(true);
      if (event.type === "error") setError(event.message);
      if (event.type === "mutation" && writable) {
        try {
          const next = mergeDrawioEdit(currentXml.current, event.previous, event.xml);
          currentXml.current = next;
          draft.edit(page.id, next, page.xml);
          setError("");
        } catch (failure) {
          setError(failure.message);
          reload();
        }
      }
    },
    onError(message) {
      setError(message || label("无法打开 draw.io 画布。", "Could not open the draw.io canvas."));
    },
  });

  return <>
    <div className="taoffice-drawio-toolbar" role="group" aria-label={label("draw.io 工具栏", "draw.io controls")}>
      <label>{label("页面", "Page")}{" "}
        <select className="taomni-input" data-testid="taoffice-drawio-page" value={index} disabled={draft.saving}
          onChange={(event) => {
            setSelection(null);
            setLoaded(false);
            setIndex(Number(event.target.value));
          }}>
          {diagram.pages.map((item, number) => <option key={item.id} value={number}>{item.name}</option>)}
        </select>
      </label>
      {writable && <>
        <Button data-testid="taoffice-drawio-undo" disabled={!draft.canUndo || draft.saving}
          onClick={() => { if (draft.undo()) reload(); }}>{label("撤销", "Undo")}</Button>
        <Button data-testid="taoffice-drawio-redo" disabled={!draft.canRedo || draft.saving}
          onClick={() => { if (draft.redo()) reload(); }}>{label("重做", "Redo")}</Button>
        <Button data-testid="taoffice-drawio-save" variant="primary" busy={draft.saving} disabled={!loaded}
          onClick={() => void draft.save({ allowUnedited: true }).catch(() => {})}>
          {label("另存为 draw.io…", "Save draw.io copy…")}
        </Button>
      </>}
      {["out", "in", "fit"].map((direction, position) => (
        <Button key={direction} disabled={!loaded} onClick={() => canvas.send({ type: "zoom", direction })}>
          {[label("缩小", "Zoom out"), label("放大", "Zoom in"), label("适合窗口", "Fit")][position]}
        </Button>
      ))}
    </div>
    {(!loaded && !error) && <p role="status" className="taoffice-visio-status">
      {label("正在加载图形…", "Loading diagram…")}
    </p>}
    {error && <div className="taoffice-drawio-toolbar">
      <p role="alert">{error}</p>
      <Button onClick={reload}>{label("重试", "Retry")}</Button>
    </div>}
    {draft.error && <p role="alert" className="taoffice-visio-status">{draft.error}</p>}
    {draft.output && <p role="status" className="taoffice-visio-status" data-testid="taoffice-drawio-saved">
      {label("已保存 draw.io 副本。", "Saved draw.io copy.")} {draft.output}
    </p>}
    {missingImages > 0 && <p role="status" className="taoffice-visio-status">
      {label("部分图片引用仅在线可用，已保留源引用。", "Some images require an online source. Their references are preserved.")}
    </p>}
    <div className="taoffice-drawio-workspace" data-testid="taoffice-drawio-editor" data-ready={loaded ? "true" : "false"}
      data-dirty={draft.dirty ? "true" : "false"}>
      <iframe ref={canvas.frame} title={label("可编辑图形画布", "Diagram canvas")} sandbox="allow-scripts"
        className="taoffice-drawio-canvas" data-testid="taoffice-drawio-canvas" />
      <DrawioProperties objects={objects} selection={selection} disabled={!loaded || draft.saving} writable={writable}
        onSelect={(id) => canvas.send({ type: "select", id })} onAction={canvas.send} label={label} />
    </div>
  </>;
}

export function DrawioEditor({ source, label }) {
  const [result, setResult] = useState(null);
  const [attempt, retry] = useState(0);
  useEffect(() => {
    let disposed = false;
    source.read().then(async (blob) => {
      if (blob.size > DRAWIO_MAX_BYTES) throw new Error(label("draw.io 文件超过 20 MiB。", "The draw.io file exceeds 20 MiB."));
      const text = await blob.text();
      if (!disposed) setResult({ source, attempt, diagram: openDrawio(text) });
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
      : <DrawioWorkspace diagram={result.diagram} source={source} label={label} />}
  </section>;
}
