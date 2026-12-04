export { createDocument } from "./createDocument.js";

import {
  editWordStructure, wordDocumentForStructure, WORD_BODY_STRUCTURE, WORD_REVIEW_PARTS,
} from "./docxPackage.js";
import { WordEditingPage } from "./WordEditingPage.jsx";
import { useWordFormattingRibbon } from "./WordFormatRibbon.jsx";
import { useWordFormatEngine } from "./useWordFormatEngine.js";
import { wordLayoutTab } from "./WordLayoutRibbon.jsx";
import { useWordReview } from "./WordReview.jsx";
import { wordFormatting } from "./wordFormatting.js";
import { renderWordPreview } from "./wordPreview.js";
import { useDocumentDraft } from "../../../crates/taomni-plugin-api/frontend/documentDraft.js";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { DocumentRibbon, documentHistoryShortcut } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentRibbon.jsx";
import { DocumentSaveConflict } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentSaveConflict.jsx";
import { opensWordEditor, useWordPreview } from "./useWordPreview.js";
import { WordFind, wordFindGroup } from "./WordFind.jsx";
import { useWordFind } from "./useWordFind.js";
import { useWordPagination } from "./useWordPagination.js";
import { wordPageLayout } from "./wordPageLayout.js";
import styles from "./wordViewer.css?inline";

const { React, i18n, icons } = globalThis.__taomniHost;
const { useEffect, useId, useMemo, useRef, useState } = React;

export default function WordViewer({ document: source, active }) {
  const { locale } = i18n.useLocale();
  const label = (zh, en) => locale === "zh-CN" ? zh : en;
  const { state, legacy, retry, cancel } = useWordPreview(source);

  return <section className="taoffice-word" aria-label={source.name} data-testid="taoffice-word">
    <style>{styles}</style>
    {state.phase === "ready"
      ? <LoadedWord source={source} document={state.document} preview={state.preview}
          active={active} label={label} legacy={legacy} />
      : <WordPreviewStatus state={state} legacy={legacy} label={label} retry={retry} cancel={cancel} />}
  </section>;
}

function WordPreviewStatus({ state, legacy, label, retry, cancel }) {
  const [copiedError, setCopiedError] = useState(null);
  if (state.phase === "converting") {
    const progress = label("正在转换 Word 文档…", "Converting Word document…");
    return <div className="taoffice-word-loading">
      <span role="status"><icons.Loader2 aria-hidden="true" className="size-3.5 animate-spin" />{progress}</span>
      <Button onClick={cancel} data-testid="taoffice-word-conversion-cancel">{label("取消转换", "Cancel conversion")}</Button>
    </div>;
  }
  if (state.phase === "opening") {
    return <p className="taoffice-word-feedback" role="status">{label("正在打开 Word 文档…", "Opening Word document…")}</p>;
  }
  const cancelled = state.phase === "cancelled";
  const failure = state.error?.message;
  const errors = {
    limits: label("此 Word 文档超出预览限制。请用办公软件打开。",
      "This Word document exceeds the preview limits. Open it in your office app."),
    engine: label("无法加载 Word 转换器。请重试。",
      "Could not load the Word converter. Retry the conversion."),
    format: label("无法转换此 Word 文档。请确认文件完整且没有密码保护，或用办公软件另存为 DOCX。",
      "Could not convert this Word document. Check for damage or password protection, or save it as DOCX in your office app."),
  };
  const message = cancelled ? label("已取消 Word 文档转换。", "Word conversion cancelled.")
    : errors[failure] ?? (legacy ? errors.format : String(state.error));
  return <div className="taoffice-word-feedback">
    <p role={cancelled ? "status" : "alert"} data-testid="taoffice-word-error">{message}</p>
    <div className="taoffice-word-loading">
      <Button onClick={retry} data-testid="taoffice-word-retry">{label("重试", "Retry")}</Button>
      {!cancelled && legacy && <Button onClick={() => {
        void navigator.clipboard.writeText(message).then(
          () => setCopiedError({ state, success: true }),
          () => setCopiedError({ state, success: false }),
        );
      }}>{label("复制错误详情", "Copy error details")}</Button>}
    </div>
    {copiedError?.state === state && <p role={copiedError.success ? "status" : "alert"}>
      {copiedError.success ? label("已复制错误详情。", "Error details copied.")
        : label("无法访问剪贴板。可选中上方错误详情复制。", "Clipboard unavailable. Select the error message to copy it.")}
    </p>}
  </div>;
}

function LoadedWord({ source, document: originalDocument, preview: initialPreview, active, label, legacy }) {
  const [editMode, setEditMode] = useState(() => opensWordEditor(source, originalDocument, legacy));
  const [preview, setPreview] = useState(initialPreview);
  const [previewError, setPreviewError] = useState("");
  const [previewing, setPreviewing] = useState(false);
  const toggle = useRef(null);
  const editor = useRef(null);
  const workspace = useRef(null);
  const previewFrame = useRef(null);
  const [zoom, setZoom] = useState(100);
  const [composing, setComposing] = useState(false);
  const conversionNote = useId();
  const formatEngine = useWordFormatEngine(originalDocument);
  const draft = useDocumentDraft(source, formatEngine.write, { concurrentEdits: true });
  const structure = draft.edits.get(WORD_BODY_STRUCTURE);
  const reviewParts = draft.edits.get(WORD_REVIEW_PARTS);
  const document = useMemo(() => wordDocumentForStructure(originalDocument, structure, reviewParts),
    [originalDocument, structure, reviewParts]);
  const review = useWordReview({ document, draft, editing: editMode, active, workspace, label });
  const model = useMemo(() => wordFormatting(document.xml), [document]);
  const format = useWordFormattingRibbon({ document, model, draft, engine: formatEngine, editing: editMode, platform: source.platform, label });
  const baseLayout = useMemo(() => editMode ? wordPageLayout(document, model) : null, [document, editMode, model]);
  const layout = useWordPagination({ document, model, workspace, base: baseLayout, draft, active, composing, engine: formatEngine });
  const [selectedParagraph, setSelectedParagraph] = useState(document.paragraphs[0]?.index);
  const hasTextBox = [...document.textBoxes.values()].some((boxes) => boxes.length);
  const canEdit = !!source.saveCopy && (document.paragraphs.length > 0 || hasTextBox);
  const finder = useWordFind({
    active, platform: source.platform, workspace, previewFrame, layout, draft,
    canReplace: canEdit, onReplace: () => setEditMode(true), label,
  });
  const saveOriginal = canEdit && !!source.saveOriginal && !legacy;
  const conflict = saveOriginal && draft.error.startsWith("conflict:");
  const copyLabel = legacy ? label("保存 DOCX 副本…", "Save DOCX copy…") : label("另存副本…", "Save a copy…");

  function applyPreviewZoom() {
    const page = previewFrame.current?.contentDocument?.body;
    if (page) page.style.zoom = String(zoom / 100);
  }
  useEffect(applyPreviewZoom, [zoom]);

  useEffect(() => {
    if (active && editMode && !finder.open) editor.current?.focus({ preventScroll: true });
  }, [editMode]);

  useEffect(() => {
    if (editMode) return;
    if (!draft.edits.size && initialPreview != null) {
      setPreview(initialPreview);
      setPreviewError("");
      setPreviewing(false);
      return;
    }
    const render = new AbortController();
    setPreviewing(true);
    setPreviewError("");
    void renderWordPreview(originalDocument, draft.edits, render.signal)
      .then((updated) => { if (!render.signal.aborted) setPreview(updated); })
      .catch((failure) => { if (!render.signal.aborted) setPreviewError(String(failure)); })
      .finally(() => { if (!render.signal.aborted) setPreviewing(false); });
    return () => render.abort();
  }, [originalDocument, draft.edits, editMode, initialPreview]);

  function save() { void draft.save().catch(() => {}); }
  function showPreview() {
    review.select(null);
    format.select(null);
    setComposing(false);
    setEditMode(false);
    toggle.current?.focus();
  }
  return <div className="taoffice-word-content" onKeyDown={(event) => {
    if (!active || event.nativeEvent.isComposing || event.keyCode === 229 || event.target.closest('[role="dialog"]')) return;
    if (finder.keyboard(event)) return;
    if (format.keyboard(event)) return;
    if (canEdit && !finder.contains(event.target) && documentHistoryShortcut(event, source.platform, draft)) return;
    if (editMode && event.key === "Escape" && legacy) {
      event.preventDefault();
      event.stopPropagation();
      showPreview();
    } else if ((source.platform === "macos" ? event.metaKey : event.ctrlKey)
      && !event.altKey && !event.shiftKey && event.key.toLowerCase() === "s" && draft.dirty) {
      event.preventDefault();
      event.stopPropagation();
      save();
    }
  }}>
    <DocumentRibbon name={source.name} platform={source.platform} label={label}
      draft={draft} canSave={canEdit && draft.dirty} onSave={save}
      saveLabel={saveOriginal ? label("保存", "Save") : copyLabel}
      saveTestId={canEdit ? saveOriginal ? "taoffice-document-save" : "taoffice-word-save" : undefined}
      copy={saveOriginal && <Button data-testid="taoffice-word-save" disabled={!draft.dirty || draft.saving}
        onClick={() => void draft.save({ copy: true }).catch(() => {})}>{copyLabel}</Button>}
      testId="taoffice-word-ribbon"
      menuGroups={[{ label: label("视图", "View"), testId: "taoffice-menu-view", children: [
        { label: label("阅读视图", "Reading view"), checked: !editMode, disabled: !canEdit,
          testId: "taoffice-menu-reading", onClick: showPreview },
        { label: label("编辑视图", "Editing view"), checked: editMode, disabled: !canEdit, onClick: () => setEditMode(true) },
        { label: label("实际大小 (100%)", "Actual size (100%)"), onClick: () => setZoom(100) },
      ] }]}
      groupsByTab={[
        { id: "home", label: label("开始", "Home"), fileGroupLast: true, groups: [...(canEdit ? [...format.groups, {
          label: label("编辑", "Editing"),
          content: <div className="taoffice-word-edit-tools">
            <Button ref={toggle} data-testid="taoffice-word-edit" aria-pressed={editMode}
              disabled={!canEdit} aria-describedby={legacy ? conversionNote : undefined}
              onClick={() => editMode ? showPreview() : setEditMode(true)}>
              {editMode ? label("阅读视图", "Reading view") : label("编辑文档", "Edit document")}
            </Button>
            {saveOriginal && source.openRecovery && <Button data-testid="taoffice-document-open-backups"
              disabled={draft.saving} onClick={source.openRecovery}>
              {label("恢复上一版本…", "Restore previous version…")}
            </Button>}
            {source.openDrafts && <Button data-testid="taoffice-document-open-drafts" disabled={draft.saving} onClick={source.openDrafts}>
              {label("恢复草稿…", "Recover draft…")}
            </Button>}
          </div>,
        }] : []), wordFindGroup({ finder, platform: source.platform, canEdit, enterEdit: () => setEditMode(true), label })] },
        wordLayoutTab({ model, paragraph: selectedParagraph, draft, canEdit, label }),
        { id: "review", label: label("审阅", "Review"), groups: review.groups },
        { id: "view", label: label("视图", "View"), groups: [{
          label: label("显示比例", "Zoom"),
          content: <>
            <Button disabled={zoom <= 50} onClick={() => setZoom(value => Math.max(50, value - 10))}>{label("缩小", "Zoom out")}</Button>
            <Button onClick={() => setZoom(100)}>100%</Button>
            <Button disabled={zoom >= 200} onClick={() => setZoom(value => Math.min(200, value + 10))}>{label("放大", "Zoom in")}</Button>
          </>,
        }] },
      ]} />
    {legacy && <p id={conversionNote} className="taoffice-word-conversion" data-testid="taoffice-word-conversion">
      {label("分页、文本框和复杂布局可能在转换后变化。可将编辑结果保存为 DOCX 副本。",
        "Page breaks, text boxes, and complex layouts may change during conversion. Edits can be saved as a DOCX copy.")}
    </p>}
    {conflict && <DocumentSaveConflict source={source} draft={draft} label={label} />}
    {draft.draftError && <p role="status" className="taoffice-word-feedback">
      {label("当前草稿尚未落盘。", "The current draft has not been stored.")} {draft.draftError}
    </p>}
    {!conflict && (draft.error || previewError) && <p className="taoffice-word-feedback" role="alert">{draft.error || previewError}</p>}
    {format.failure && <p className="taoffice-word-feedback" role="status">
      {label("无法更改所选文字的格式。", "Could not format the selected text.")}
    </p>}
    {draft.output && <p className="taoffice-word-feedback" role="status" data-testid="taoffice-word-output">{draft.output}</p>}
    {!canEdit && !source.readOnly && <p className="taoffice-word-feedback" role="status">
      {label("此文档没有可编辑的段落。", "This document has no editable paragraphs.")}
    </p>}
    {previewing && !editMode && <p className="taoffice-word-feedback" role="status">{label("正在更新预览…", "Updating preview…")}</p>}
    <div className="taoffice-word-workspace" ref={workspace} tabIndex={-1}
      onCompositionStartCapture={() => setComposing(true)} onCompositionEndCapture={() => setComposing(false)}>
      {finder.open && <WordFind finder={finder} editing={editMode} label={label} />}
      {layout ? <WordEditingPage document={document} model={model} layout={layout} draft={draft} editor={editor} label={label}
        active={active} format={format} review={review}
        matches={finder.highlights} activeMatch={finder.index} styleCatalog={format.catalog} formatEngine={formatEngine.kind}
        zoom={zoom / 100} platform={source.platform} selectParagraph={setSelectedParagraph} onSelectRange={(range) => {
          review.select(range);
          format.select(range);
        }} onStructure={(operation) => {
          const result = editWordStructure(document, draft.edits, operation);
          return result && draft.replaceEdits(result.edits) ? result.focus : null;
        }} /> : preview != null && <iframe ref={previewFrame} onLoad={() => { applyPreviewZoom(); finder.previewLoaded(); }} className="taoffice-word-preview"
          data-testid="taoffice-word-preview" sandbox="allow-same-origin"
          title={label("Word 页面预览", "Word page preview")} srcDoc={preview} />}
      {review.pane}
    </div>
    {review.dialog}
    <footer className="taoffice-word-statusbar">
      <span>
        {editMode ? label("编辑", "Editing") : label("阅读", "Reading")}
        {!!layout?.pages.length && <span className="taoffice-word-page-count" data-testid="taoffice-word-page-count">
          {label("共 " + layout.pages.length + " 页", layout.pages.length + (layout.pages.length === 1 ? " page" : " pages"))}
        </span>}
      </span>
      <div role="group" aria-label={label("文档缩放", "Document zoom")}>
        <Button data-testid="taoffice-word-zoom-out" aria-label={label("缩小", "Zoom out")}
          disabled={zoom <= 50} onClick={() => setZoom(value => Math.max(50, value - 10))}>−</Button>
        <Button data-testid="taoffice-word-zoom-reset" aria-label={label("重置缩放至 100%", "Reset zoom to 100%")}
          onClick={() => setZoom(100)}>{zoom}%</Button>
        <Button data-testid="taoffice-word-zoom-in" aria-label={label("放大", "Zoom in")}
          disabled={zoom >= 200} onClick={() => setZoom(value => Math.min(200, value + 10))}>+</Button>
      </div>
    </footer>
  </div>;
}
