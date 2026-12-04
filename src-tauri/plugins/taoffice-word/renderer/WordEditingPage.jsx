import { DocumentTextInput } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentTextInput.jsx";
import { MAX_PARAGRAPH_LENGTH } from "./wordXml.js";
import { wordBulletLayout } from "./wordBulletLayout.js";
import { indentKey, TWIPS_PER_INCH } from "./wordFormatting.js";
import { wordParagraphStyle } from "./wordPageLayout.js";
import { WordFindText } from "./WordFind.jsx";
import { WordPageFields } from "./WordPageFields.jsx";
import { WordParagraphEditor } from "./WordParagraphEditor.jsx";
import { setWordParagraphSelection, wordParagraphEditor, wordParagraphSelection, wordSelectedPictureSides } from "./wordParagraphSelection.js";
import { useWordRangeEditing } from "./useWordRangeEditing.js";
import { wordParagraphAlignment, wordParagraphStyleId } from "./wordParagraphMarks.js";
import { wordBodyPictures } from "./wordPictures.js";
import { WordTextBox } from "./WordTextBox.jsx";
import { useWordContextMenu } from "./useWordContextMenu.jsx";
import { ordinaryWordParagraph } from "./wordParagraphStructure.js";

const { React } = globalThis.__taomniHost;

export function WordEditingPage({ document, model, layout, draft, editor, label, zoom, active = true,
  selectParagraph, onSelectRange, onStructure, matches, activeMatch, styleCatalog, formatEngine, platform, format, review }) {
  const { pages, sections, sectionStyles, formatting, textBoxes, parityFillers, decorations, pageNumbers } = layout;
  const bullets = React.useMemo(() => wordBulletLayout(document.parts, model, styleCatalog), [document.parts, model, styleCatalog]);
  const [pictures, setPictures] = React.useState(() => new Map());
  React.useLayoutEffect(() => {
    const urls = [];
    try {
      setPictures(wordBodyPictures(model, document.parts, "word/document.xml", urls));
    } catch (error) {
      urls.forEach(url => URL.revokeObjectURL(url));
      throw error;
    }
    return () => urls.forEach(url => URL.revokeObjectURL(url));
  }, [model, document.parts]);
  const previousSelection = React.useRef(null);
  const surface = React.useRef(null);
  const focusRequest = React.useRef(null);
  const [selectedBox, setSelectedBox] = React.useState(null);
  const [structureNotice, setStructureNotice] = React.useState("");
  const firstBoxPage = document.paragraphs.length ? -1 : textBoxes.findIndex((boxes) => boxes.length);
  const contextMenu = useWordContextMenu({
    document, model, draft, surface, bullets, format, review, active, focusRequest,
    selectParagraph, onSelectRange, onStructure, setSelectedBox, setStructureNotice, label, platform,
  });

  React.useLayoutEffect(() => {
    const focus = focusRequest.current;
    focusRequest.current = null;
    if (!focus) return;
    const control = wordParagraphEditor(surface.current, focus.index);
    if (!control) return;
    control.focus();
    setWordParagraphSelection(control, focus.caret);
  }, [document]);

  function restoreBody() {
    const previous = previousSelection.current;
    if (!previous) return false;
    const control = wordParagraphEditor(surface.current, previous.index);
    if (!control) return false;
    control.focus({ preventScroll: true });
    setWordParagraphSelection(control, previous.start, previous.end, previous.direction);
    return true;
  }

  function rememberSelection(paragraph, range, text) {
    if (!range) return;
    const { start, end, direction } = range;
    previousSelection.current = { index: paragraph.index, start, end, direction };
    onSelectRange({ index: paragraph.index, revisions: paragraph.revisions, start, end, selectedText: text.slice(start, end),
      trackable: !paragraph.revisions && ordinaryWordParagraph(model, model.nodes[paragraph.index]) });
  }

  function handleParagraphKey(event, paragraph, range) {
    if (event.defaultPrevented || event.nativeEvent.isComposing || event.keyCode === 229) return;
    if (event.key === "Enter") event.preventDefault();
    if (!range || event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
    const { start, end } = range;
    const kind = event.key === "Enter" ? "split"
      : event.key === "Backspace" && start === 0 && end === 0 ? "merge" : null;
    if (!kind) return;
    try {
      const pictureSides = kind === "split" ? wordSelectedPictureSides(event.currentTarget) : undefined;
      const focus = onStructure({ kind, index: paragraph.index, start, end, pictureSides });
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

  const rangeEditing = useWordRangeEditing({ surface, active, docx: document, onStructure, focusRequest,
    setNotice: setStructureNotice, onSelectRange, label });

  function renderBlock(block) {
    const key = `${block.kind}-${block.index ?? ""}-${block.order}`;
    if (block.kind === "table") return <table key={key} style={{ width: block.width }}>
      {!!block.columns.length && <colgroup>{block.columns.map((width, column) => <col key={column} style={{ width }} />)}</colgroup>}
      <tbody>{block.rows.map((row, index) => <tr key={index} style={{ height: block.rowHeights[index] }}>{row.map((cell, col) =>
        <td key={col} colSpan={cell.span} style={cell.style}>{cell.blocks.map(renderBlock)}</td>)}</tr>)}</tbody>
    </table>;
    const content = renderParagraph(block, key);
    const bullet = bullets.get(block.index);
    if (!bullet) return content;
    const indent = Number(draft.edits.get(indentKey(block.index)) ?? bullet.indent);
    return <div key={key} className="taoffice-word-bullet" style={{ marginInlineStart: indent / TWIPS_PER_INCH + "in" }}>
      <span className="taoffice-word-bullet-marker" aria-hidden="true"
        style={{ insetInlineStart: -bullet.hanging / TWIPS_PER_INCH + "in" }}>{bullet.glyph}</span>
      {content}
    </div>;
  }

  function renderParagraph(block, key) {
    const { paragraph, heading, align } = block;
    const highlights = matches?.get(block);
    const blockPictures = pictures.get(block.index);
    if (!paragraph && blockPictures?.length) {
      let offset = 0;
      return <p key={key} style={{ textAlign: align }}>{blockPictures.map((picture, index) => {
        const before = block.text.slice(offset, picture.offset);
        offset = picture.offset;
        return <React.Fragment key={index}>{before}<img className="taoffice-word-picture" src={picture.src}
          data-word-picture-path={picture.path} alt={picture.alt}
          style={{ ...picture.style, width: picture.width, height: picture.height }} /></React.Fragment>;
      })}{block.text.slice(offset)}</p>;
    }
    if (!paragraph) return <p key={key} style={{ textAlign: align }}>
      <WordFindText text={block.text || "\u00a0"} matches={highlights} selected={activeMatch} />
    </p>;
    const value = draft.edits.get(paragraph.id) ?? paragraph.text;
    const styleId = wordParagraphStyleId(model, styleCatalog, paragraph.index);
    const alignment = wordParagraphAlignment(model, styleCatalog, paragraph.index);
    const paragraphStyle = wordParagraphStyle(block, formatting, draft.edits, alignment);
    if (bullets.has(block.index)) delete paragraphStyle.marginInlineStart;
    const name = paragraph.tableDepth ? label("表格单元格段落", "Table cell paragraph") : label("正文段落", "Body paragraph");
    const fieldLabel = name + " " + (paragraph.index + 1);
    function focusParagraph() {
      setSelectedBox(null);
      selectParagraph(paragraph.index);
    }
    function editParagraph(text) {
      setStructureNotice("");
      draft.edit(paragraph.id, text, paragraph.text);
    }
    const inputRef = paragraph === document.paragraphs[0] ? editor : undefined;
    if (!paragraph.revisions) return <WordParagraphEditor key={key} docx={document} model={model} styleCatalog={styleCatalog}
      paragraph={paragraph} pictures={blockPictures} styleId={styleId} value={value} paragraphStyle={paragraphStyle} heading={heading}
      matches={highlights} activeMatch={matches ? activeMatch : undefined} platform={platform} inputRef={inputRef}
      name={fieldLabel} onFocus={focusParagraph} onSelect={(range, text) => rememberSelection(paragraph, range, text)}
      onStructure={(event, range) => handleParagraphKey(event, paragraph, range)} onEdit={editParagraph}
      onClipboardText={contextMenu.recordClipboardText} onRangeComposition={rangeEditing.finishComposition} />;
    return <div key={key} className="taoffice-word-line" data-heading={heading} data-word-style={styleId} style={paragraphStyle}>
      <span aria-hidden="true"><WordFindText text={value} matches={highlights} selected={activeMatch} />{"\u200b"}</span>
      <DocumentTextInput as="textarea" data-testid="taoffice-word-paragraph" data-index={paragraph.id} rows={1}
        data-word-paragraph={paragraph.index} data-word-style={styleId} data-location={paragraph.tableDepth ? "table" : "body"}
        ref={inputRef} aria-label={fieldLabel} value={value} maxLength={MAX_PARAGRAPH_LENGTH} readOnly
        aria-description={label("请先在审阅中处理修订。", "Resolve tracked changes in Review to edit this paragraph.")}
        onFocus={(event) => {
          focusParagraph();
          rememberSelection(paragraph, wordParagraphSelection(event.currentTarget), value);
        }}
        onSelect={(event) => rememberSelection(paragraph, wordParagraphSelection(event.currentTarget), value)} />
    </div>;
  }
  return <div ref={surface} tabIndex={-1} className="taoffice-word-edit-surface" data-testid="taoffice-word-editor"
    data-format-engine={formatEngine} data-pagination={layout.measured ? "betteroffice" : "compatibility"}
    {...rangeEditing.handlers} onContextMenu={contextMenu.onContextMenu} onKeyDown={contextMenu.onKeyDown}>
    {structureNotice && <p role="status" className="taoffice-word-feedback" data-testid="taoffice-word-structure-status">{structureNotice}</p>}
    {pages.map((blocks, index) => {
      const section = sections[index];
      const { orientation, ...paper } = sectionStyles[section];
      const blank = parityFillers.has(index);
      const pageNumber = index + 1;
      return <article key={index} className="taoffice-word-sheet" data-testid="taoffice-word-sheet" data-page={index + 1}
        data-orientation={orientation} data-parity-blank={blank || undefined}
        aria-label={blank ? label("第 " + pageNumber + " 页（空白页）", "Blank page " + pageNumber)
          : label("第 " + pageNumber + " 页", "Page " + pageNumber)} style={{ ...paper, zoom }}>
        <WordPageFields decorations={decorations[index]} sheet={pageNumbers[index]} total={pages.length} paper={paper} />
        {blocks.map(renderBlock)}
        {textBoxes[index].map((box, item) => {
          const selection = index + "/" + box.id;
          return <WordTextBox key={box.id} box={box} paper={paper} draft={draft} label={label}
            selected={selectedBox === selection} select={() => { setSelectedBox(selection); onSelectRange(null); }} restoreBody={restoreBody}
            firstControl={index === firstBoxPage && item === 0 ? editor : undefined} />;
        })}
      </article>;
    })}
    {contextMenu.menu}
  </div>;
}
