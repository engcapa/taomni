import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button.tsx";
import { SlideNavigation } from "./SlideNavigation.jsx";
import { SlideCanvas } from "./SlideCanvas.jsx";
import { SlideViewport } from "./SlideViewport.jsx";
import { PresentationNotesPage } from "./PresentationNotesPage.jsx";
import { presentationViews } from "./PresentationViewTabs.jsx";

const { React } = globalThis.__taomniHost;
const { useEffect, useMemo, useRef, useState } = React;

function navigateSandbox(frame) {
  if (globalThis.__taomniHost.sandboxedModuleDocuments) {
    frame.src = new URL(/* @vite-ignore */ "./slide-engine.sandbox.html", import.meta.url).href;
    return;
  }
  // API 1 hosts released before the sandbox-document route can use the script asset.
  const script = new URL(/* @vite-ignore */ "./slide-engine.js", import.meta.url).href;
  const policy = "default-src 'none'; script-src " + script
    + "; img-src blob: data:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'";
  frame.srcdoc = '<!doctype html><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="'
    + policy + '"><script src="' + script + '"></script>';
}

const TIMEOUT = 25_000;

function isSameSlide(previous, next) {
  return previous?.bytes === next.bytes && previous.slide === next.slide && previous.editingBox === next.editingBox
    && previous.width === next.width && previous.height === next.height;
}

export function SlidePreview({ bytes, slide, width, height, description, label, titles, slideIds, active, select, reorder,
  platform, changeStructure, thumbnailActions, canvas, transition, onImageReady, sidePanel, view, notes, workspace, children }) {
  const frame = useRef(null);
  const previewImage = useRef(null);
  const [previewedTransition, setPreviewedTransition] = useState(null);
  const thumbnails = useMemo(() => new Map(), [bytes]);
  const [visible, setVisible] = useState([]);
  const [, updateThumbnails] = useState(0);
  const viewName = workspace?.selected ?? "normal";
  useEffect(() => () => {
    for (const url of thumbnails.values()) if (url) URL.revokeObjectURL(url);
    thumbnails.clear();
  }, [thumbnails]);
  const [editor, setEditor] = useState(null);
  const request = useRef({});
  const slideId = slideIds?.[slide];
  const editingBox = active && canvas && viewName === "normal" && editor?.path === slideId ? editor.id : null;
  request.current = { bytes, slide, slideId, editingBox, width, height, thumbnails, visible: viewName === "notes" ? [] : visible };
  const connection = useRef(null);
  const [attempt, setAttempt] = useState(0);
  const [result, setResult] = useState(null);
  const [decoded, setDecoded] = useState(null);

  useEffect(() => {
    const endpoint = frame.current;
    if (!endpoint) return;
    let port;
    let closed = false;
    let pending;
    let completed;
    let loadedBytes;
    let sequence = 0;
    let timeout;
    let url;
    function resetTimeout(target) {
      clearTimeout(timeout);
      timeout = setTimeout(() => fail(target ?? request.current, target ? "render-timeout" : "connect-timeout"), TIMEOUT);
    }
    function fail(target, failure) {
      if (closed) return;
      close();
      if (target.thumbnailOnly) {
        if (target.thumbnails === request.current.thumbnails) target.thumbnails.set(target.slide, null);
        setAttempt(value => value + 1);
        return;
      }
      setResult({ ...target, failure });
    }
    function pump() {
      if (!port || closed || pending) return;
      const desired = request.current;
      const thumbnailOnly = isSameSlide(completed, desired);
      const index = thumbnailOnly ? desired.visible.find(index => !desired.thumbnails.has(index)) : desired.slide;
      if (index === undefined) return;
      pending = { ...desired, slide: index, thumbnailOnly, id: ++sequence };
      const changedSource = loadedBytes !== desired.bytes;
      const buffer = changedSource ? desired.bytes.slice().buffer : undefined;
      resetTimeout(pending);
      port.postMessage(
        { id: sequence, index, width: desired.width, height: desired.height, bytes: buffer, thumbnailOnly,
          editing: !thumbnailOnly && desired.editingBox ? { path: desired.slideId, id: desired.editingBox } : null },
        buffer ? [buffer] : [],
      );
    }
    function close() {
      if (closed) return;
      closed = true;
      clearTimeout(timeout);
      window.removeEventListener("message", connect);
      port?.close();
      if (url) URL.revokeObjectURL(url);
    }
    function receive({ data }) {
      if (closed) return;
      if (!pending || data.id !== pending.id) return;
      clearTimeout(timeout);
      const rendered = pending;
      pending = undefined;
      const blob = data.png instanceof ArrayBuffer && data.png.byteLength > 0
        ? new Blob([data.png], { type: "image/png" }) : null;
      if (rendered.thumbnailOnly) {
        if (request.current.thumbnails === rendered.thumbnails) {
          rendered.thumbnails.set(rendered.slide, blob ? URL.createObjectURL(blob) : null);
          updateThumbnails(value => value + 1);
        }
        pump();
        return;
      }
      if (!blob) {
        fail(rendered, "render-failed");
        return;
      }
      loadedBytes = rendered.bytes;
      completed = rendered;
      if (isSameSlide(completed, request.current)) {
        if (url) URL.revokeObjectURL(url);
        url = URL.createObjectURL(blob);
        setResult({ ...completed, url });
      }
      pump();
    }
    function connect(event) {
      if (closed || port || event.source !== endpoint.contentWindow
        || event.data !== "taoffice-ppt-renderer" || event.ports.length !== 1) return;
      [port] = event.ports;
      port.onmessage = receive;
      port.onmessageerror = () => fail(pending ?? request.current, "message-error");
      window.removeEventListener("message", connect);
      pump();
    }
    window.addEventListener("message", connect);
    resetTimeout();
    connection.current = pump;
    navigateSandbox(endpoint);
    return () => {
      connection.current = null;
      close();
    };
  }, [attempt]);

  function retry() {
    setResult(null);
    setAttempt((value) => value + 1);
  }

  useEffect(() => {
    if (result?.failure && !isSameSlide(result, request.current)) {
      retry();
      return;
    }
    connection.current?.();
  }, [bytes, slide, width, height, result, visible, viewName, editingBox]);

  const current = isSameSlide(result, request.current) ? result : null;
  const image = current?.url ?? (slideId && result?.slideId === slideId && !current?.failure ? result?.url : null);
  useEffect(() => {
    // The previous image can remain visible while this revision renders.
    if (!transition || !current?.url || decoded !== current.url || !previewImage.current
      || transition === previewedTransition?.request) return;
    const target = previewImage.current;
    const effect = transition.effect;
    const reduceMotion = target.ownerDocument.defaultView.matchMedia("(prefers-reduced-motion: reduce)").matches;
    setPreviewedTransition({ request: transition, image });
    if (reduceMotion) return;
    const frames = effect === "push" ? [{ transform: "translateX(8px)", opacity: .65 }, { transform: "translateX(0)", opacity: 1 }]
      : [{ opacity: .3 }, { opacity: 1 }];
    const animation = target.animate(frames, { duration: 200, easing: "ease-out" });
    return () => animation.cancel();
  }, [transition, current?.url, decoded]);
  const transitionPlayed = transition && previewedTransition?.request === transition && previewedTransition.image === image;
  const content = image ? <img ref={previewImage} key={image} src={image} alt={description} data-testid="taoffice-ppt-preview"
    data-transition-preview={transitionPlayed ? transition.effect : undefined}
    data-image-ready={current?.url === image && decoded === image} onLoad={(event) => {
      setDecoded(image);
      if (current?.url === image) onImageReady?.(event.currentTarget);
    }}
    onError={() => setResult(value => value?.url === image
      ? { ...value, url: undefined, failure: "image-decode" } : value)} /> : current?.failure ? <>
    <p role="alert" data-render-error={current.failure} className="taoffice-ppt-feedback">{label("无法显示幻灯片。", "Could not display the slide.")}</p>
    <Button onClick={retry}>{label("重试", "Retry")}</Button>
  </> : <p role="status" className="taoffice-ppt-feedback">{label("正在渲染幻灯片…", "Rendering slide…")}</p>;
  const alternate = viewName === "normal" && (typeof children === "function" ? children(content) : children);
  const busy = !current || (Boolean(current.url) && decoded !== current.url);
  const page = viewName === "normal" && view && !alternate ? <SlideViewport size={view.size} zoom={view.zoom} onFitChange={view.onFitChange}
    description={description} busy={busy}>
    {(extent) => canvas ? <SlideCanvas key={slideId} extent={extent} active={active}
      onEditing={setEditor} boxes={canvas.boxes} draft={canvas.draft} requested={canvas.requested}
      connector={canvas.connector} connections={canvas.connections} actions={canvas.actions}
      onSelect={canvas.onSelect} textCommands={canvas.textCommands} dimensions={canvas.dimensions} path={slideId} busy={canvas.busy}
      platform={platform} label={label}>{content}</SlideCanvas> : content}
  </SlideViewport> : null;
  const navigation = (sorter) => <SlideNavigation key={sorter ? "sorter" : "normal"}
      titles={titles} slideIds={slideIds} selected={slide} active={active} thumbnails={thumbnails}
      width={width} height={height} select={select} reorder={reorder} observe={setVisible} label={label}
      hiddenSlides={workspace?.hiddenSlides} platform={platform} changeStructure={changeStructure} thumbnailActions={thumbnailActions} sorter={sorter} />;
  const normal = <>
    {titles && navigation()}
    {view ? <div className="taoffice-ppt-center">{alternate || page}{notes}</div>
      : alternate || <div className="taoffice-ppt-slide" aria-busy={busy} aria-label={description}>{content}</div>}
    {sidePanel}
  </>;

  return <>
    <iframe key={attempt} ref={frame} title={label("幻灯片渲染引擎", "Slide rendering engine")}
      sandbox="allow-scripts" hidden />
    {workspace ? presentationViews.map(({ id, zh, en }) => <div key={id}
      id={workspace.id + "-" + id} className={"taoffice-ppt-view-panel taoffice-ppt-" + (id === "notes" ? "notes-panel" : id)} role="tabpanel"
      aria-label={label(zh, en)} aria-labelledby={workspace.id + "-status-" + id} hidden={id !== viewName}>
      {id === viewName && (id === "normal" ? normal : id === "sorter" ? navigation(workspace.sorter)
        : <PresentationNotesPage slide={slide} count={titles.length} select={select} width={width} height={height}
          description={description} busy={busy} preview={content} notes={notes} label={label} />)}
    </div>) : <div className="taoffice-ppt-normal">{normal}</div>}
  </>;
}
