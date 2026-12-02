import { PdfAnnotationList } from "./PdfAnnotationList.jsx";
import { PdfPagePartition } from "./PdfPagePartition.jsx";

const { React } = globalThis.__taomniHost;
const { useId } = React;

export function PdfEditPanel({
  draft, pdf, sourceNumber, page, count, onPageAction, annotations, tool, onTool, note, onNote, textMarkup,
  onUndo, onClose, label, active, onPartitioned, tab,
}) {
  const heading = useId();
  const pagesLocked = draft.saving || !draft.canAssemble;
  const markupLocked = draft.saving || !draft.canAnnotate;
  const pages = tab === "page";
  const protect = tab === "protect";
  const canUseTool = !markupLocked && (!protect || draft.canProtect);
  return <section tabIndex={-1} aria-labelledby={heading} className="taoffice-pdf-form taoffice-pdf-edit"
    data-testid="taoffice-pdf-edit" onKeyDown={(event) => {
      if (!active || event.nativeEvent.isComposing || event.keyCode === 229 || event.defaultPrevented) return;
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        onClose();
      }
    }}>
    <div className="taoffice-pdf-form-actions">
      <h3 id={heading}>{pages ? label("页面管理", "Page management")
        : protect ? label("涂黑与清理", "Redaction and sanitization") : label("批注工具", "Annotation tools")}</h3>
      {pages && <button type="button" className="taomni-btn" data-testid="taoffice-pdf-edit-save" data-variant="primary"
        disabled={!draft.dirty || draft.saving} aria-busy={draft.saving}
        onClick={() => void draft.save({ copy: true }).catch(() => {})}>
        {label("保存副本…", "Save a copy…")}
      </button>}
      <button type="button" className="taomni-btn" data-testid="taoffice-pdf-edit-close" onClick={onClose}>
        {label("关闭编辑面板", "Close editing panel")}
      </button>
    </div>
    {pages && <div className="taoffice-pdf-form-actions" aria-label={label("当前页", "Current page")}>
      <button type="button" className="taomni-btn" data-testid="taoffice-pdf-edit-rotate" disabled={pagesLocked}
        onClick={() => onPageAction("rotate")}>{label("旋转页面", "Rotate page")}</button>
      <button type="button" className="taomni-btn" data-testid="taoffice-pdf-edit-earlier" disabled={pagesLocked || page <= 1}
        onClick={() => onPageAction("earlier")}>{label("向前移动", "Move earlier")}</button>
      <button type="button" className="taomni-btn" data-testid="taoffice-pdf-edit-later" disabled={pagesLocked || page >= count}
        onClick={() => onPageAction("later")}>{label("向后移动", "Move later")}</button>
      <button type="button" className="taomni-btn" data-testid="taoffice-pdf-edit-remove" disabled={pagesLocked || count <= 1}
        onClick={() => onPageAction("remove")}>{label("移除当前页", "Remove page")}</button>
    </div>}
    {pages && <PdfPagePartition draft={draft} sourceNumber={sourceNumber} page={page} count={count}
      active={active} label={label} onPartitioned={onPartitioned} />}
    {pages && !draft.canAssemble && <p role="status">{label("此 PDF 的权限不允许整理页面。", "The PDF permissions disallow rearranging pages.")}</p>}
    {tab === "annotate" && !draft.canAnnotate && <p role="status">
      {label("此 PDF 的权限不允许添加批注。", "The PDF permissions disallow adding annotations.")}
    </p>}
    {tab === "annotate" && textMarkup}
    {!pages && <div className="taoffice-pdf-form-actions">
      <label className="taoffice-pdf-edit-choice">
        {label("批注工具", "Annotation tool")}
        <select className="taomni-input" data-testid="taoffice-pdf-edit-tool" value={tool}
          onChange={(event) => onTool(event.currentTarget.value)} disabled={!canUseTool}>
          <option value="">{label("选择文本", "Select text")}</option>
          {protect ? <option value="redact">{label("标记涂黑区域", "Mark redaction area")}</option> : <>
            <option value="highlight">{label("高亮区域", "Highlight area")}</option>
            <option value="box">{label("方框", "Rectangle")}</option>
            <option value="ink">{label("墨迹", "Ink")}</option>
            <option value="note">{label("便笺", "Note")}</option>
          </>}
        </select>
      </label>
      {tool === "note" && <input className="taomni-input" data-testid="taoffice-pdf-edit-note"
        aria-label={label("便笺内容", "Note text")} placeholder={label("便笺内容", "Note text")}
        maxLength={1000} value={note} disabled={markupLocked} onChange={(event) => onNote(event.currentTarget.value)} />}
      <button type="button" className="taomni-btn" data-testid="taoffice-pdf-edit-undo" disabled={markupLocked || !draft.canUndoMarkup(sourceNumber)}
        onClick={onUndo}>{label("撤销此页最近的批注", "Undo last annotation on this page")}</button>
    </div>}
    {!pages && <PdfAnnotationList pdf={pdf} number={sourceNumber} annotations={annotations} label={label} />}
  </section>;
}
