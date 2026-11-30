import { openPdf, PasswordResponses } from "./pdfDocument.js";
import { MAX_PAGE_SCALE, MIN_PAGE_SCALE, pageNumber, stepPageScale } from "./pdfGeometry.js";
import { PdfPage } from "./PdfPage.jsx";
import { PdfOutline, PdfSearch } from "./PdfNavigation.jsx";
import { PdfThumbnails } from "./PdfThumbnails.jsx";
import { PdfPassword } from "./PdfPassword.jsx";
import { PdfForms } from "./PdfForms.jsx";
import { PdfEditPanel } from "./PdfEditPanel.jsx";
import { PdfProtection } from "./PdfProtection.jsx";
import { changePageLayout, originalPages } from "./pdfEditorState.js";
import { usePdfForms } from "./usePdfForms.js";
import { openPdfHost } from "./pdfHost.js";
import { DocumentSaveConflict } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentSaveConflict.jsx";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { LockKeyhole } from "lucide-react";
import styles from "./pdfViewer.css?inline";

const { React, i18n } = globalThis.__taomniHost;
const { useCallback, useEffect, useMemo, useRef, useState } = React;

export default function PdfViewer({ document: source, active, api }) {
  const { locale } = i18n.useLocale();
  const label = (zh, en) => locale === "zh-CN" ? zh : en;
  const [pdf, setPdf] = useState(null);
  const [nativeDocument, setNativeDocument] = useState(null);
  const [savedNotice, setSavedNotice] = useState("");
  const [revision, retry] = useState(0);
  const [failure, setFailure] = useState("");
  const [challenge, setChallenge] = useState(null);
  const [cancelled, setCancelled] = useState(false);
  const [page, setPage] = useState(1);
  const [pageInput, setPageInput] = useState("1");
  const [pageError, setPageError] = useState(false);
  const [zoom, setZoom] = useState(null);
  const [scale, setScale] = useState(null);
  const [rotation, setRotation] = useState(0);
  const [viewportWidth, setViewportWidth] = useState(0);
  const [navigation, setNavigation] = useState("thumbnails");
  const [highlight, setHighlight] = useState("");
  const [tool, setTool] = useState("");
  const [note, setNote] = useState("");
  const [formRevision, setFormRevision] = useState(0);
  const [previewRevision, setPreviewRevision] = useState(0);
  const updateFormPreview = useCallback(() => setFormRevision((value) => value + 1), []);
  const saveForm = useRef(null);
  const viewport = useRef(null);
  const searchInput = useRef(null);
  const searchReturnFocus = useRef(null);
  const thumbnailButton = useRef(null);
  const focusThumbnails = useRef(false);
  const outlineButton = useRef(null);
  const formButton = useRef(null);
  const editorButton = useRef(null);
  const published = useRef(null);
  const credential = useRef(null);
  const isMac = source.platform === "macos";
  const modifier = isMac ? "⌘" : "Ctrl";
  const pages = useMemo(() => originalPages(pdf?.numPages ?? 0), [pdf]);
  const nativeWrite = Boolean(api?.native && source.saveCopy);
  const engine = nativeDocument?.pdf === pdf ? nativeDocument : null;
  const draft = usePdfForms(pdf, source, label, saveForm, updateFormPreview, pages, engine, nativeWrite, (bytes) => {
    published.current = { source, bytes };
    setSavedNotice(label(`已保存 ${source.name}`, `Saved ${source.name}`));
    setHighlight("");
    retry((value) => value + 1);
  });
  const pageCount = draft.layout.length;
  const currentPage = Math.min(page, pageCount || 1);
  const selected = draft.layout[currentPage - 1];
  const annotations = (selected && draft.markup.get(selected.number)) ?? [];

  useEffect(() => {
    let alive = true;
    let task;
    let host;
    if (published.current?.source !== source) {
      published.current = null;
      credential.current = null;
      setSavedNotice("");
    }
    let password = credential.current?.value;
    const lifetime = new AbortController();
    setPdf(null);
    setFailure("");
    setChallenge(null);
    setTool("");
    setNote("");
    if (cancelled) return;
    async function load() {
      const bytes = published.current?.bytes.slice() ?? new Uint8Array(await (await source.read()).arrayBuffer());
      if (!alive) return;
      task = openPdf(bytes, password);
      task.onPassword = (submit, reason) => {
        if (alive) setChallenge({
          submit(value) { password = value; submit(value); },
          incorrect: reason === PasswordResponses.INCORRECT_PASSWORD,
        });
      };
      const opened = await task.promise;
      if (alive) {
        credential.current = password ? { value: password } : null;
        setChallenge(null);
        setPdf(opened);
      }
      if (!alive || !nativeWrite) return;
      try {
        const original = await opened.getData();
        const opening = openPdfHost(api, { original, name: source.name, password, signal: lifetime.signal });
        password = undefined;
        host = await opening;
        if (!alive) { host.close(); return; }
        setNativeDocument({ pdf: opened, host });
      } catch (error) {
        if (alive) setNativeDocument({ pdf: opened, error: error?.message ?? String(error) });
      }
    }
    void load().catch((error) => {
      if (alive) { setChallenge(null); setFailure(String(error)); }
    });
    return () => {
      alive = false;
      password = undefined;
      lifetime.abort();
      host?.close();
      void task?.destroy().catch(() => {});
    };
  }, [source, revision, cancelled, api, nativeWrite]);

  useEffect(() => {
    const timer = window.setTimeout(() => setPreviewRevision(formRevision), 120);
    return () => window.clearTimeout(timer);
  }, [formRevision]);

  useEffect(() => {
    const node = viewport.current;
    const resize = new ResizeObserver(([entry]) => setViewportWidth(Math.round(entry.contentRect.width)));
    resize.observe(node);
    return () => resize.disconnect();
  }, []);

  function go(number, limit = pageCount) {
    const clamped = Math.max(1, Math.min(number, limit || 1));
    setPage(clamped);
    setPageInput(String(clamped));
    setPageError(false);
    viewport.current?.scrollTo(0, 0);
  }
  function goSource(number) {
    const index = draft.layout.findIndex((item) => item.number === number);
    if (index === -1) return false;
    go(index + 1);
    return true;
  }
  function changeZoom(step) {
    if (scale !== null) setZoom(stepPageScale(zoom ?? scale, step));
  }
  function changeNavigation(next) {
    setHighlight("");
    if (next !== "edit" || navigation === "edit") setTool("");
    setNavigation(next === navigation ? null : next);
  }
  function pageAction(action) {
    if (!selected) return;
    const next = action === "remove" ? draft.removePage(selected.number)
      : changePageLayout(draft.layout, selected.number, action);
    if (!next || next === draft.layout) return;
    if (action !== "remove") draft.changeLayout(next);
    const index = next.findIndex((item) => item.number === selected.number);
    go(index < 0 ? currentPage : index + 1, next.length);
  }
  function closeEditor() {
    changeNavigation(null);
    editorButton.current?.focus();
  }
  function openSearch(origin) {
    searchReturnFocus.current = origin;
    if (navigation === "search") searchInput.current?.focus();
    else changeNavigation("search");
  }
  function closeSearch() {
    changeNavigation(null);
    searchReturnFocus.current?.focus();
  }
  function closeThumbnails() {
    changeNavigation(null);
    thumbnailButton.current?.focus();
  }
  function toggleThumbnails() {
    if (navigation === "thumbnails") {
      closeThumbnails();
    } else {
      focusThumbnails.current = true;
      changeNavigation("thumbnails");
    }
  }
  function onViewerKey(event) {
    if (!active || !pdf || event.defaultPrevented || event.nativeEvent.isComposing || event.keyCode === 229
      || event.altKey || event.getModifierState("AltGraph")) return;
    const mod = isMac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
    if (!mod) return;
    if (event.key === "f" && !event.shiftKey) openSearch(document.activeElement);
    else if (event.key === "s" && !event.shiftKey && saveForm.current) void saveForm.current().catch(() => {});
    else if (!scale) return;
    else if (event.key === "+" || event.key === "=" || event.code === "NumpadAdd") changeZoom(1);
    else if (event.key === "-" || event.code === "NumpadSubtract") changeZoom(-1);
    else if (event.key === "0" || event.code === "Numpad0") setZoom(null);
    else return;
    event.preventDefault();
    event.stopPropagation();
  }

  const pageLabel = label("页码", "Page number");
  const conflict = draft.original && draft.error.startsWith("conflict:");
  const readOnlyReason = engine?.error ?? engine?.host?.info.readOnlyReason
    ?? (engine?.host?.info.signed ? label("PDF 已签名", "This PDF is signed") : "");
  const saveOutput = draft.savedCopy ? navigation === "edit" ? "taoffice-pdf-edit-output" : "taoffice-pdf-copy-output"
    : "taoffice-pdf-save-output";
  return <div className="taoffice-pdf" data-testid="taoffice-pdf" onKeyDown={onViewerKey}>
    <style>{styles}</style>
    <div className="taoffice-pdf-toolbar" role="group" aria-label={label("PDF 工具栏", "PDF controls")}>
      {draft.original && <Button data-testid="taoffice-document-save" variant="primary"
        disabled={!draft.dirty} busy={draft.saving} onClick={() => void draft.save().catch(() => {})}>
        {label("保存", "Save")}
      </Button>}
      {source.openDrafts && <Button data-testid="taoffice-document-open-drafts"
        disabled={draft.saving} onClick={source.openDrafts}>
        {label("恢复草稿…", "Recover draft…")}
      </Button>}
      <button type="button" className="taomni-btn" data-testid="taoffice-pdf-previous"
        disabled={!pdf || currentPage <= 1} onClick={() => go(currentPage - 1)}>{label("上一页", "Previous page")}</button>
      <form onSubmit={(event) => {
        event.preventDefault();
        const number = pageNumber(pageInput, pageCount);
        if (number === null) setPageError(true);
        else go(number);
      }}>
        <input className="taomni-input" data-testid="taoffice-pdf-page-number" aria-label={pageLabel}
          aria-invalid={pageError} inputMode="numeric" value={pageInput} disabled={!pdf}
          onChange={(event) => { setPageInput(event.target.value); setPageError(false); }}
          onKeyDown={(event) => {
            if (event.key === "Escape" && pageInput !== String(currentPage)) {
              event.stopPropagation();
              go(currentPage);
            }
          }} />
        <span data-testid="taoffice-pdf-page-count" className="tabular-nums">/ {pageCount || "—"}</span>
      </form>
      <button type="button" className="taomni-btn" data-testid="taoffice-pdf-next"
        disabled={!pdf || currentPage >= pageCount} onClick={() => go(currentPage + 1)}>{label("下一页", "Next page")}</button>
      <button type="button" className="taomni-btn" data-testid="taoffice-pdf-zoom-out"
        title={`${label("缩小", "Zoom out")} (${modifier}+-)`}
        disabled={!pdf || scale === null || (zoom ?? scale) <= MIN_PAGE_SCALE} onClick={() => changeZoom(-1)}>{label("缩小", "Zoom out")}</button>
      <button type="button" className="taomni-btn" data-testid="taoffice-pdf-zoom-in"
        title={`${label("放大", "Zoom in")} (${modifier}+=)`}
        disabled={!pdf || scale === null || (zoom ?? scale) >= MAX_PAGE_SCALE} onClick={() => changeZoom(1)}>{label("放大", "Zoom in")}</button>
      <button type="button" className="taomni-btn" data-testid="taoffice-pdf-fit"
        title={`${label("适应宽度", "Fit width")} (${modifier}+0)`}
        disabled={!pdf} aria-pressed={zoom === null} onClick={() => setZoom(null)}>{label("适应宽度", "Fit width")}</button>
      <button type="button" className="taomni-btn" data-testid="taoffice-pdf-rotate"
        disabled={!pdf} onClick={() => setRotation((value) => (value + 90) % 360)}>{label("向右旋转", "Rotate right")}</button>
      <button type="button" className="taomni-btn" data-testid="taoffice-pdf-find"
        title={`${label("查找文字", "Find text")} (${modifier}+F)`}
        disabled={!pdf} aria-expanded={navigation === "search"}
        onClick={(event) => navigation === "search" ? closeSearch() : openSearch(event.currentTarget)}>
        {label("查找文字", "Find text")}
      </button>
      <button ref={outlineButton} type="button" className="taomni-btn" data-testid="taoffice-pdf-outline-toggle"
        disabled={!pdf} aria-expanded={navigation === "outline"} onClick={() => changeNavigation("outline")}>
        {label("大纲", "Outline")}
      </button>
      <Button ref={thumbnailButton} data-testid="taoffice-pdf-thumbnails-toggle" disabled={!pageCount}
        aria-expanded={navigation === "thumbnails"} onClick={toggleThumbnails}>
        {label("缩略图", "Thumbnails")}
      </Button>
      {draft.fields.length > 0 && <button ref={formButton} type="button" className="taomni-btn" data-testid="taoffice-pdf-form-toggle"
        aria-expanded={navigation === "form"} onClick={() => changeNavigation("form")}>
        {label("表单字段", "Form fields")}
      </button>}
      {draft.canEditPages && <button ref={editorButton} type="button" className="taomni-btn" data-testid="taoffice-pdf-edit-toggle"
        aria-expanded={navigation === "edit"} onClick={() => navigation === "edit" ? closeEditor() : changeNavigation("edit")}>
        {label("编辑页面", "Edit pages")}
      </button>}
    </div>
    {pdf && nativeWrite && !engine && <p role="status">{label("正在准备 PDF 编辑…", "Preparing PDF editing…")}</p>}
    {readOnlyReason && <div className="taoffice-pdf-form-actions">
      <p role="status">{readOnlyReason}</p>
      <Button onClick={() => void source.openSystem().catch((reason) => setFailure(String(reason)))}>
        {label("用系统应用打开", "Open in system app")}
      </Button>
    </div>}
    {draft.saving && <p role="status">{label("正在保存 PDF…", "Saving PDF…")}</p>}
    {draft.status && <p role="status" data-testid={saveOutput}>{draft.status}</p>}
    {pdf && savedNotice && !draft.dirty && !draft.status
      && <p role="status" data-testid="taoffice-pdf-save-output">{savedNotice}</p>}
    {draft.error && !conflict && <p role="alert" className="taoffice-pdf-error">{draft.error}</p>}
    {draft.draftError && <p role="status" className="taoffice-pdf-error">
      {label("当前草稿尚未落盘。", "The current draft has not been stored.")} {draft.draftError}
    </p>}
    {conflict && <DocumentSaveConflict label={label} source={source} draft={draft} />}
    {pageError && <p role="alert" data-testid="taoffice-pdf-page-error">
      {label("请输入文档范围内的页码。", "Enter a page number within the document.")}</p>}
    {pdf && navigation === "search" && <PdfSearch pdf={pdf} layout={draft.layout} label={label} input={searchInput}
      onMatch={(number, query) => { setHighlight(query); if (number) goSource(number); }}
      onClose={closeSearch} />}
    {pdf && <PdfForms form={draft} label={label} active={active} expanded={navigation === "form"}
      onPage={goSource}
      onClose={() => { changeNavigation(null); formButton.current?.focus(); }} />}
    {selected && navigation === "edit" && <PdfEditPanel draft={draft} pdf={pdf} sourceNumber={selected.number} page={currentPage} count={pageCount}
      onPageAction={pageAction} annotations={annotations} tool={tool} onTool={setTool} note={note} onNote={setNote}
      onUndo={() => draft.undoMarkup(selected.number)} onClose={closeEditor} label={label} active={active}
      onPartitioned={(remaining) => go(currentPage, remaining.length)} />}
    {pdf && navigation === "edit" && <PdfProtection draft={draft} label={label} active={active} source={source} />}
    <div className="taoffice-pdf-reading">
      {pdf && navigation === "outline" && <PdfOutline pdf={pdf} label={label} onGo={goSource}
        onClose={() => { changeNavigation(null); outlineButton.current?.focus(); }} />}
      {pdf && navigation === "thumbnails" && <PdfThumbnails pdf={pdf} layout={draft.layout}
        page={currentPage} active={active} formRevision={previewRevision} initialFocus={focusThumbnails.current}
        onSelect={go} onClose={closeThumbnails} label={label} />}
      <div className="taoffice-pdf-viewport" ref={viewport} tabIndex={0} aria-label={source.name}
        data-testid="taoffice-pdf-viewport">
        {failure && <div className="taoffice-pdf-error">
          <p role="alert" data-testid="taoffice-pdf-error">{label("无法读取 PDF。", "Cannot read PDF.")} {failure}</p>
          <button type="button" className="taomni-btn" data-testid="taoffice-pdf-retry"
            onClick={() => { go(1); retry((value) => value + 1); }}>{label("重试", "Retry")}</button>
        </div>}
        {!pdf && !failure && !challenge && !cancelled && <p role="status">{label("正在读取 PDF…", "Reading PDF…")}</p>}
        {challenge && <PdfPassword active={active} challenge={challenge} label={label}
          onSubmit={(password) => {
            setChallenge({ submit: null, incorrect: false });
            challenge.submit(password);
          }} onCancel={() => {
            setCancelled(true);
            viewport.current?.focus();
          }} />}
        {cancelled && <div className="taoffice-pdf-locked">
          <p role="status">{label("PDF 已锁定", "PDF is locked")}</p>
          <button type="button" className="taomni-btn" data-testid="taoffice-pdf-password-open" onClick={() => setCancelled(false)}>
            {label("输入密码", "Enter password")}
          </button>
        </div>}
        {pdf && selected && viewportWidth > 0 && <PdfPage
          key={selected.number + "/" + (zoom ?? viewportWidth + "fit") + "/" + (selected.rotation + rotation)}
          pdf={pdf} number={currentPage} sourceNumber={selected.number} zoom={zoom}
          rotation={(selected.rotation + rotation) % 360} highlight={highlight} onScale={setScale}
          markup={{ tool: active && !draft.saving ? tool : "", note, annotations,
            onAdd: (annotation) => draft.addMarkup(selected.number, annotation) }}
          formRevision={previewRevision}
          viewportWidth={zoom ? 0 : viewportWidth} label={label} />}
      </div>
    </div>
    {engine?.host?.info.encrypted && <p role="status" className="taoffice-pdf-security" data-testid="taoffice-pdf-security">
      <LockKeyhole size={14} aria-hidden="true" />{label("已加密 · 已解锁", "Encrypted · Unlocked")}
    </p>}
  </div>;
}
