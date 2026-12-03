import { WorkspaceFileSlot } from "../../../crates/taomni-plugin-api/frontend/ui/WorkspaceFileSlot.js";
export { createDocument } from "./createDocument.js";

import { openPdf, PasswordResponses } from "./pdfDocument.js";
import { stepPageScale } from "./pdfGeometry.js";
import { PdfPageStrip } from "./PdfPageStrip.jsx";
import { usePdfPageStrip } from "./usePdfPageStrip.js";
import { PdfSearch } from "./PdfNavigation.jsx";
import { PdfNavigationRail } from "./PdfNavigationRail.jsx";
import { PdfPassword } from "./PdfPassword.jsx";
import { PdfForms } from "./PdfForms.jsx";
import { PdfEditPanel } from "./PdfEditPanel.jsx";
import { PdfTextMarkupCommands } from "./PdfTextMarkupCommands.jsx";
import { PDF_DEFAULT_HIGHLIGHT, selectedPdfTextQuads } from "./pdfTextMarkup.js";
import { PdfProtection } from "./PdfProtection.jsx";
import { PdfReadingBar } from "./PdfReadingBar.jsx";
import { PdfReadingTools } from "./PdfReadingTools.jsx";
import { PdfRibbon } from "./PdfRibbon.jsx";
import { PdfContextMenu, pdfContextMenuAvailable } from "./PdfContextMenu.jsx";
import { changePageLayout, originalPages } from "./pdfEditorState.js";
import { usePdfForms } from "./usePdfForms.js";
import { usePdfHandTool } from "./usePdfHandTool.js";
import { usePdfTextSelection } from "./usePdfTextSelection.js";
import { openPdfHost } from "./pdfHost.js";
import { DocumentSaveConflict } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentSaveConflict.jsx";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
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
  const [pageJump, setPageJump] = useState(0);
  const [zoom, setZoom] = useState(null);
  const [rotation, setRotation] = useState(0);
  const [readingTool, setReadingTool] = useState("select");
  const [navigation, setNavigation] = useState("thumbnails");
  const [searchOpen, setSearchOpen] = useState(false);
  const [tab, setTab] = useState("home");
  const [ribbonExpanded, setRibbonExpanded] = useState(true);
  const [fillForm, setFillForm] = useState(true);
  const [fieldListOpen, setFieldListOpen] = useState(false);
  const [highlight, setHighlight] = useState("");
  const [highlightColor, setHighlightColor] = useState(PDF_DEFAULT_HIGHLIGHT);
  const [tool, setTool] = useState("");
  const [note, setNote] = useState("");
  const [contextMenu, setContextMenu] = useState(null);
  const [formRevision, setFormRevision] = useState(0);
  const [previewRevision, setPreviewRevision] = useState(0);
  const updateFormPreview = useCallback(() => setFormRevision((value) => value + 1), []);
  const saveForm = useRef(null);
  const viewport = useRef(null);
  const searchInput = useRef(null);
  const searchReturnFocus = useRef(null);
  const thumbnailButton = useRef(null);
  const railReturnFocus = useRef(null);
  const focusRailPanel = useRef(false);
  const ribbon = useRef(null);
  const published = useRef(null);
  const credential = useRef(null);
  const isMac = source.platform === "macos";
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
  const canFillForm = draft.canEdit && draft.fields.some(({ editable }) => editable);
  const fieldListVisible = tab === "form" && ribbonExpanded && fieldListOpen;
  const currentPage = Math.min(page, pageCount || 1);
  const selected = draft.layout[currentPage - 1];
  const annotations = (selected && draft.markup.get(selected.number)) ?? [];
  const strip = usePdfPageStrip({ pdf, layout: draft.layout, viewport, page: currentPage, jump: pageJump,
    zoom, rotation, active, onPage: selectPage });
  const { scale } = strip;
  const handTool = usePdfHandTool(active && Boolean(pdf && selected) && readingTool === "hand");
  const textSelection = usePdfTextSelection(viewport, ribbon, active && Boolean(pdf) && readingTool === "select" && !tool);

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
    if (!active) setContextMenu(null);
  }, [active, source]);

  function selectPage(number) {
    setPage(number);
    setPageInput(String(number));
    setPageError(false);
  }
  function go(number, limit = pageCount) {
    if (number !== currentPage) textSelection.discard();
    selectPage(Math.max(1, Math.min(number, limit || 1)));
    setPageJump((value) => value + 1);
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
  function activateTab(next) {
    if (next !== tab) {
      setTool("");
      setFieldListOpen(false);
    }
    if (next === "form") setFormMode(true);
    setTab(next);
    setRibbonExpanded(true);
  }
  function toggleRibbon() {
    if (ribbonExpanded) setTool("");
    setRibbonExpanded(!ribbonExpanded);
  }
  function selectReadingTool(next) {
    setReadingTool(next);
    setFillForm(false);
    setTool("");
    if (next === "hand") textSelection.discard();
  }
  function setFormMode(enabled) {
    if (enabled) setReadingTool("select");
    setFillForm(enabled);
  }
  function selectAnnotationTool(next) {
    if (next) setReadingTool("select");
    setTool(next);
  }
  function pageActionFor(sourceNumber, action) {
    const position = draft.layout.findIndex((item) => item.number === sourceNumber);
    if (position < 0) return;
    const next = action === "remove" ? draft.removePage(sourceNumber)
      : changePageLayout(draft.layout, sourceNumber, action);
    if (!next || next === draft.layout) return;
    if (action !== "remove") draft.changeLayout(next);
    const index = next.findIndex((item) => item.number === sourceNumber);
    go(index < 0 ? Math.min(position + 1, next.length) : index + 1, next.length);
  }
  function pageAction(action) {
    if (selected) pageActionFor(selected.number, action);
  }
  function markSelectedText(kind, color) {
    if (!active || !draft.canAnnotate || draft.saving || tool) return false;
    const selection = textSelection.read();
    if (!selection) return false;
    const number = Number(selection.page.dataset.sourcePage);
    const item = strip.visible.find((entry) => entry.number === number);
    const sourcePage = item?.model?.page;
    if (!sourcePage) return false;
    const geometry = sourcePage.getViewport({ scale: item.scale, rotation: (sourcePage.rotate + item.angle) % 360 });
    const quads = selectedPdfTextQuads(selection, geometry);
    if (!quads.length) return false;
    draft.addMarkup(number, { kind, quads, color });
    const position = draft.layout.findIndex((entry) => entry.number === number);
    if (position !== currentPage - 1) selectPage(position + 1);
    return true;
  }
  function closeEditor() {
    setTool("");
    setRibbonExpanded(false);
    ribbon.current?.querySelector('[role="tab"][aria-selected="true"]')?.focus();
  }
  function closeForm() {
    setFillForm(false);
    setFieldListOpen(false);
    closeEditor();
  }
  function focusForm() {
    setFieldListOpen(false);
    setTab("form");
  }
  function openSearch(origin) {
    if (searchOpen) {
      searchInput.current?.focus();
      return;
    }
    searchReturnFocus.current = origin;
    setSearchOpen(true);
  }
  function closeSearch() {
    setSearchOpen(false);
    setHighlight("");
    const origin = searchReturnFocus.current;
    if (origin?.isConnected) origin.focus();
    else viewport.current?.focus();
  }
  function closeNavigation(origin = railReturnFocus.current ?? thumbnailButton.current) {
    setNavigation(null);
    if (origin?.isConnected) origin.focus();
    else (ribbon.current?.querySelector('[role="tab"][aria-selected="true"]') ?? viewport.current)?.focus();
  }
  function toggleNavigation(next, origin) {
    if (navigation === next) {
      closeNavigation(origin);
      return;
    }
    railReturnFocus.current = origin;
    focusRailPanel.current = true;
    setNavigation(next);
  }
  function openViewportContextMenu(event, pointer) {
    if (!active || !pdf || !selected || !pdfContextMenuAvailable()) return;
    if (event.target instanceof Element && event.target.closest("input, textarea, select, button, [role='dialog']")) return;
    event.preventDefault();
    event.stopPropagation();
    const sel = textSelection.read();
    const selectedText = sel?.range?.toString().trim() ?? "";
    const point = pointer && (event.clientX || event.clientY) ? { x: event.clientX, y: event.clientY } : null;
    if (sel && selectedText) {
      setContextMenu({ kind: "text", text: sel.range.toString(), trigger: viewport.current, point });
      return;
    }
    viewport.current?.focus({ preventScroll: true });
    setContextMenu({ kind: "page", trigger: viewport.current, point });
  }
  function onViewportKey(event) {
    if (!active || !pdf || event.nativeEvent.isComposing || event.keyCode === 229 || event.altKey) return;
    if (!event.ctrlKey && !event.metaKey && (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10"))) {
      openViewportContextMenu(event, false);
      return;
    }
    if (event.target !== event.currentTarget || event.ctrlKey || event.metaKey || event.shiftKey) return;
    if (event.key === "PageUp") go(currentPage - 1);
    else if (event.key === "PageDown") go(currentPage + 1);
    else return;
    event.preventDefault();
    event.stopPropagation();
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

  const conflict = draft.original && draft.error.startsWith("conflict:");
  const readOnlyReason = engine?.error ?? engine?.host?.info.readOnlyReason
    ?? (engine?.host?.info.signed ? label("PDF 已签名", "This PDF is signed") : "");
  const saveOutput = draft.savedCopy ? tab === "page" ? "taoffice-pdf-edit-output" : "taoffice-pdf-copy-output"
    : "taoffice-pdf-save-output";
  return <div className="taoffice-pdf" data-testid="taoffice-pdf" onKeyDown={onViewerKey}>
    <style>{styles}</style>
    <div className="taoffice-pdf-toolbar" role="group" aria-label={label("PDF 文件操作", "PDF file actions")}>
      <WorkspaceFileSlot fileItems={[
        ...(draft.original ? [{ label: label("保存", "Save"), disabled: !draft.dirty || draft.saving, onClick: () => void draft.save().catch(() => {}) }] : []),
        ...(source.openDrafts ? [{ label: label("恢复草稿…", "Recover draft…"), disabled: draft.saving, onClick: source.openDrafts }] : []),
      ]} groups={[{ label: label("视图", "View"), children: [
        { label: label("适应宽度", "Fit width"), disabled: !pdf, checked: zoom === null, onClick: () => setZoom(null) },
        { label: label("上一页", "Previous page"), disabled: currentPage <= 1, onClick: () => go(currentPage - 1) },
        { label: label("下一页", "Next page"), disabled: currentPage >= pageCount, onClick: () => go(currentPage + 1) },
      ] }]} />
      {draft.original && <Button data-testid="taoffice-document-save" variant="primary"
        disabled={!draft.dirty} busy={draft.saving} onClick={() => void draft.save().catch(() => {})}>
        {label("保存", "Save")}
      </Button>}
      {source.openDrafts && <Button data-testid="taoffice-document-open-drafts"
        disabled={draft.saving} onClick={source.openDrafts}>
        {label("恢复草稿…", "Recover draft…")}
      </Button>}
      <span className="taoffice-pdf-title" data-taomni-tooltip={source.name}>{source.name}</span>
    </div>
    <PdfRibbon label={label} ready={Boolean(selected && (!nativeWrite || engine))} tab={tab} expanded={ribbonExpanded}
      activate={activateTab} toggle={toggleRibbon} root={ribbon}>
      {(current) => {
        if (current === "home") return <div className="taoffice-pdf-toolbar" role="group"
          aria-label={label("查找与视图", "Find and view")}>
          <Button data-testid="taoffice-pdf-fit" disabled={!pdf} aria-pressed={zoom === null}
            onClick={() => setZoom(null)}>{label("适应宽度", "Fit width")}</Button>
          <Button data-testid="taoffice-pdf-find" disabled={!pdf} aria-expanded={searchOpen}
            onClick={(event) => searchOpen ? closeSearch() : openSearch(event.currentTarget)}>
            {label("查找文字", "Find text")}
          </Button>
          <PdfReadingTools label={label} ready={Boolean(pdf && selected)} readingTool={readingTool}
            onChange={selectReadingTool} />
          <Button data-testid="taoffice-pdf-outline-toggle" disabled={!pdf} aria-expanded={navigation === "outline"}
            onClick={(event) => toggleNavigation("outline", event.currentTarget)}>
            {label("大纲", "Outline")}
          </Button>
          <Button ref={thumbnailButton} data-testid="taoffice-pdf-thumbnails-toggle" disabled={!pageCount}
            aria-expanded={navigation === "thumbnails"} onClick={(event) => toggleNavigation("thumbnails", event.currentTarget)}>
            {label("缩略图", "Thumbnails")}
          </Button>
        </div>;
        if (current === "form") return <PdfForms form={draft} label={label} active={active}
          listOpen={fieldListOpen} onToggleList={() => setFieldListOpen((open) => !open)}
          onPage={goSource} onClose={closeForm} />;
        if (!selected) return null;
        return <>
          <PdfEditPanel draft={draft} pdf={pdf} sourceNumber={selected.number} page={currentPage} count={pageCount}
            onPageAction={pageAction} annotations={annotations} tool={tool} onTool={selectAnnotationTool} note={note} onNote={setNote}
            onUndo={() => draft.undoMarkup(selected.number)} onClose={closeEditor} label={label} active={active}
            textMarkup={current === "annotate" && <PdfTextMarkupCommands label={label} selected={textSelection.selected}
              disabled={!active || draft.saving || !draft.canAnnotate} areaTool={Boolean(tool)}
              color={highlightColor} onColor={setHighlightColor} onMark={markSelectedText} />}
            onPartitioned={(remaining) => go(currentPage, remaining.length)} tab={current} />
          {current === "protect" && <PdfProtection draft={draft} label={label} active={active} source={source} />}
        </>;
      }}
    </PdfRibbon>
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
    {pdf && searchOpen && <PdfSearch pdf={pdf} layout={draft.layout} label={label} input={searchInput}
      onMatch={(number, query) => { setHighlight(query); if (number) goSource(number); }}
      onClose={closeSearch} />}
    <div className="taoffice-pdf-reading">
      {pdf && navigation && <PdfNavigationRail pdf={pdf} layout={draft.layout} page={currentPage} active={active}
        formRevision={previewRevision} mode={navigation} focusPanel={focusRailPanel.current}
        onSelectPage={go} onGoSource={goSource} onClose={() => closeNavigation()} label={label}
        onThumbnailContextMenu={(request) => {
          if (pdfContextMenuAvailable()) setContextMenu({ kind: "thumbnail", ...request });
        }}
        onMode={(mode) => { focusRailPanel.current = false; setNavigation(mode); }} />}
      <div className="taoffice-pdf-viewport" ref={viewport} tabIndex={0} aria-label={source.name}
        data-testid="taoffice-pdf-viewport" data-reading-tool={pdf ? readingTool : undefined}
        {...handTool} onScroll={strip.onScroll} onKeyDown={onViewportKey}
        onMouseDown={(event) => {
          if (event.button === 2 && textSelection.read()) event.preventDefault();
        }}
        onContextMenu={(event) => openViewportContextMenu(event, true)}>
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
        {pdf && selected && <PdfPageStrip strip={strip} page={currentPage} label={label} highlight={highlight}
          tool={active && !draft.saving ? tool : ""} note={note} markup={draft.markup} onMark={draft.addMarkup}
          pageFields={active && canFillForm && fillForm && !fieldListVisible && !tool
            ? { form: draft, onFocus: focusForm, onClose: closeForm } : undefined}
          formRevision={previewRevision} />}
      </div>
    </div>
    <PdfReadingBar ready={Boolean(pdf)} page={currentPage} pageCount={pageCount} pageInput={pageInput} pageError={pageError}
      onPageInput={setPageInput} onPageError={setPageError} go={go} scale={scale}
      changeZoom={changeZoom} setZoom={setZoom}
      rotate={() => setRotation((value) => (value + 90) % 360)} encrypted={Boolean(engine?.host?.info.encrypted)}
      fillForm={canFillForm ? fillForm : undefined} onToggleFillForm={() => setFormMode(!fillForm)}
      label={label} />
    {active && contextMenu && <PdfContextMenu request={contextMenu} close={() => setContextMenu(null)}
      label={label} platform={source.platform} commands={{
        saving: draft.saving,
        canAnnotate: draft.canAnnotate && !tool,
        canAssemble: draft.canAssemble,
        pageCount,
        readingTool,
        fitWidth: zoom === null,
        navOpen: Boolean(navigation),
        copy: (text) => {
          const writer = globalThis.navigator?.clipboard?.writeText;
          if (typeof writer === "function") void Promise.resolve(writer.call(globalThis.navigator.clipboard, text)).catch(() => {});
        },
        mark: (kind) => { markSelectedText(kind, kind === "highlight" ? highlightColor : undefined); },
        rotateView: (delta) => setRotation((value) => (value + delta) % 360),
        selectReadingTool,
        setFitWidth: () => setZoom(null),
        openSearch,
        toggleNav: (origin) => navigation ? closeNavigation(origin) : toggleNavigation("thumbnails", origin),
        pageAction: pageActionFor,
      }} />}
  </div>;
}
