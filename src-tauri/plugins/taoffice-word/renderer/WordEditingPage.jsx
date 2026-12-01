import { DocumentTextInput } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentTextInput.jsx";
import { MAX_PARAGRAPH_LENGTH } from "./wordXml.js";
import { orientationKey } from "./wordFormatting.js";
import { wordPaperStyle, wordParagraphStyle } from "./wordPageLayout.js";
import { WordFindText } from "./WordFind.jsx";
import { WordFormattedText, wordCharacterStyle } from "./WordFormattedText.jsx";
import { wordMarkedRuns, wordParagraphAlignment, wordParagraphStyleId } from "./wordParagraphMarks.js";
import { WordTextBox } from "./WordTextBox.jsx";
import { ordinaryWordParagraph } from "./wordParagraphStructure.js";

const { React } = globalThis.__taomniHost;

export function WordEditingPage({ document, model, layout, draft, editor, label, zoom,
  selectParagraph, onSelectRange, onStructure, matches, activeMatch, styleCatalog, formatEngine }) {
  const { pages, sections, formatting, textBoxes } = layout;
  const previousSelection = React.useRef(null);
  const surface = React.useRef(null);
  const focusRequest = React.useRef(null);
  const [selectedBox, setSelectedBox] = React.useState(null);
  const [focusedParagraph, setFocusedParagraph] = React.useState(null);
  const [structureNotice, setStructureNotice] = React.useState("");
  const firstBoxPage = document.paragraphs.length ? -1 : textBoxes.findIndex((boxes) => boxes.length);

  React.useLayoutEffect(() => {
    const focus = focusRequest.current;
    focusRequest.current = null;
    if (!focus) return;
    const control = surface.current?.querySelector(`textarea[data-word-paragraph="${focus.index}"]`);
    control?.focus();
    control?.setSelectionRange(focus.caret, focus.caret);
  }, [document]);

  function restoreBody() {
    const previous = previousSelection.current;
    if (!previous?.control.isConnected) return false;
    previous.control.focus({ preventScroll: true });
    previous.control.setSelectionRange(previous.start, previous.end, previous.direction);
    return true;
  }

  function rememberSelection(event, paragraph) {
    const control = event.currentTarget;
    const { selectionStart: start, selectionEnd: end, selectionDirection: direction } = control;
    previousSelection.current = { control, start, end, direction };
    onSelectRange({ index: paragraph.index, revisions: paragraph.revisions, start, end, selectedText: control.value.slice(start, end),
      trackable: !paragraph.revisions && ordinaryWordParagraph(model, model.nodes[paragraph.index]) });
  }

  function handleParagraphKey(event, paragraph) {
    if (event.defaultPrevented) return;
    // Enter cannot insert a line break while the input method owns the text.
    if (event.key === "Enter") event.preventDefault();
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    if (event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
    const control = event.currentTarget;
    const start = control.selectionStart;
    const end = control.selectionEnd;
    const kind = event.key === "Enter" ? "split"
      : event.key === "Backspace" && start === 0 && end === 0 ? "merge" : null;
    if (!kind) return;
    try {
      const focus = onStructure({ kind, index: paragraph.index, start, end });
      if (!focus) {
        setStructureNotice(kind === "split"
          ? label("此段落无法拆分。", "This paragraph cannot be split.")
          : label("此段落无法与上一段合并。", "This paragraph cannot be merged with the preceding paragraph."));
        return;
      }
      focusRequest.current = focus;
      event.preventDefault();
      setStructureNotice("");
    } catch (failure) {
      setStructureNotice(failure?.message ?? String(failure));
    }
  }

  function renderBlock(block) {
    const key = `${block.kind}-${block.index ?? ""}-${block.order}`;
    if (block.kind === "table") return <table key={key}>
      <tbody>{block.rows.map((row, index) => <tr key={index}>{row.map((cell, col) =>
        <td key={col} colSpan={cell.span}>{cell.blocks.map(renderBlock)}</td>)}</tr>)}</tbody>
    </table>;
    const { paragraph, heading, align } = block;
    const highlights = matches?.get(block);
    if (!paragraph) return <p key={key} style={{ textAlign: align }}>
      <WordFindText text={block.text || "\u00a0"} matches={highlights} selected={activeMatch} />
    </p>;
    const value = draft.edits.get(paragraph.id) ?? paragraph.text;
    const styleId = wordParagraphStyleId(model, styleCatalog, paragraph.index);
    const runs = wordMarkedRuns(model, styleCatalog, paragraph, value);
    const common = runs[0]?.marks;
    const alignment = wordParagraphAlignment(model, styleCatalog, paragraph.index);
    const mixed = common && runs.some(({ marks }) => Object.keys(common).some((mark) => marks[mark] !== common[mark]));
    const characterStyle = common && (mixed
      ? wordCharacterStyle({ fontFamily: common.fontFamily, fontSizePt: common.fontSizePt })
      : wordCharacterStyle(common));
    const rich = mixed && paragraph.index !== focusedParagraph;
    const name = paragraph.tableDepth ? label("表格单元格段落", "Table cell paragraph") : label("正文段落", "Body paragraph");
    return <label key={key} className="taoffice-word-line" data-heading={heading} data-word-style={styleId} data-word-rich={rich || undefined}
      style={{ ...wordParagraphStyle(block, formatting, draft.edits, alignment), ...characterStyle }}>
      <span aria-hidden="true">
        {rich ? <WordFormattedText runs={runs} value={value} matches={highlights} activeMatch={activeMatch} />
          : <WordFindText text={value} matches={highlights} selected={activeMatch} />}{"\u200b"}
      </span>
      <DocumentTextInput as="textarea" data-testid="taoffice-word-paragraph" data-index={paragraph.id} rows={1}
        data-word-paragraph={paragraph.index} data-word-style={styleId}
        data-location={paragraph.tableDepth ? "table" : "body"} ref={paragraph.id === 0 ? editor : undefined}
        aria-label={name + " " + (paragraph.id + 1)} value={value} maxLength={MAX_PARAGRAPH_LENGTH} readOnly={paragraph.revisions}
        aria-description={paragraph.revisions ? label("请先在审阅中处理修订。", "Resolve tracked changes in Review to edit this paragraph.") : undefined}
        onFocus={(event) => {
          setFocusedParagraph(paragraph.index);
          rememberSelection(event, paragraph);
          setSelectedBox(null);
          selectParagraph(paragraph.index);
        }}
        onSelect={(event) => rememberSelection(event, paragraph)}
        onBlur={(event) => {
          setFocusedParagraph(null);
          rememberSelection(event, paragraph);
        }}
        onKeyDown={(event) => { if (!paragraph.revisions) handleParagraphKey(event, paragraph); }}
        onEdit={(text) => {
          if (paragraph.revisions) return;
          setStructureNotice("");
          draft.edit(paragraph.id, text.replace(/[\r\n]+$/, "").replace(/[\r\n\t]+/g, " "), paragraph.text);
        }} />
    </label>;
  }
  return <div ref={surface} className="taoffice-word-edit-surface" data-testid="taoffice-word-editor"
    data-format-engine={formatEngine} data-pagination={layout.measured ? "betteroffice" : "compatibility"}>
    {structureNotice && <p role="status" className="taoffice-word-feedback" data-testid="taoffice-word-structure-status">{structureNotice}</p>}
    {pages.map((blocks, index) => {
      const section = sections[index];
      const { orientation, ...paper } = wordPaperStyle(model, section, draft.edits.get(orientationKey(section)));
      return <article key={index} className="taoffice-word-sheet" data-testid="taoffice-word-sheet" data-page={index + 1}
        data-orientation={orientation}
        aria-label={label("第 " + (index + 1) + " 页", "Page " + (index + 1))} style={{ ...paper, zoom }}>
        {blocks.map(renderBlock)}
        {textBoxes[index].map((box, item) => {
          const selection = index + "/" + box.id;
          return <WordTextBox key={box.id} box={box} paper={paper} draft={draft} label={label}
            selected={selectedBox === selection} select={() => { setSelectedBox(selection); onSelectRange(null); }} restoreBody={restoreBody}
            firstControl={index === firstBoxPage && item === 0 ? editor : undefined} />;
        })}
      </article>;
    })}
  </div>;
}
