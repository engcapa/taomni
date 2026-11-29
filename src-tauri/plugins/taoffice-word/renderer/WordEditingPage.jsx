import { DocumentTextInput } from "../../../crates/taomni-plugin-api/frontend/ui/DocumentTextInput.jsx";
import { MAX_PARAGRAPH_LENGTH } from "./wordXml.js";
import { orientationKey } from "./wordFormatting.js";
import { wordPageLayout, wordPaperStyle, wordParagraphStyle } from "./wordPageLayout.js";
import { WordTextBox } from "./WordTextBox.jsx";

const { React } = globalThis.__taomniHost;

export function WordEditingPage({ document, model, draft, editor, label, zoom, selectParagraph }) {
  const { pages, sections, formatting, textBoxes } = React.useMemo(() => wordPageLayout(document, model), [document, model]);
  const previousSelection = React.useRef(null);
  const [selectedBox, setSelectedBox] = React.useState(null);
  const firstBoxPage = document.paragraphs.length ? -1 : textBoxes.findIndex((boxes) => boxes.length);

  function restoreBody() {
    const previous = previousSelection.current;
    if (!previous?.control.isConnected) return false;
    previous.control.focus({ preventScroll: true });
    previous.control.setSelectionRange(previous.start, previous.end, previous.direction);
    return true;
  }

  function rememberSelection(event) {
    const control = event.currentTarget;
    previousSelection.current = { control, start: control.selectionStart,
      end: control.selectionEnd, direction: control.selectionDirection };
  }

  function renderBlock(block, key) {
    if (block.kind === "table") return <table key={key}>
      <tbody>{block.rows.map((row, index) => <tr key={index}>{row.map((cell, col) =>
        <td key={col} colSpan={cell.span}>{cell.blocks.map(renderBlock)}</td>)}</tr>)}</tbody>
    </table>;
    const { paragraph, heading, align } = block;
    if (!paragraph) return <p key={key} style={{ textAlign: align }}>{block.text || "\u00a0"}</p>;
    const value = draft.edits.get(paragraph.id) ?? paragraph.text;
    const name = paragraph.tableDepth ? label("表格单元格段落", "Table cell paragraph") : label("正文段落", "Body paragraph");
    return <label key={key} className="taoffice-word-line" data-heading={heading}
      style={wordParagraphStyle(block, formatting, draft.edits)}>
      <span aria-hidden="true">{value + "\u200b"}</span>
      <DocumentTextInput as="textarea" data-testid="taoffice-word-paragraph" data-index={paragraph.id} rows={1}
        data-location={paragraph.tableDepth ? "table" : "body"} ref={paragraph.id === 0 ? editor : undefined}
        aria-label={name + " " + (paragraph.id + 1)} value={value} maxLength={MAX_PARAGRAPH_LENGTH}
        onFocus={(event) => {
          rememberSelection(event);
          setSelectedBox(null);
          selectParagraph(paragraph.index);
        }}
        onSelect={rememberSelection}
        onBlur={rememberSelection}
        onKeyDown={event => {
          if (event.key === "Enter" && !event.nativeEvent.isComposing && event.keyCode !== 229) event.preventDefault();
        }}
        onEdit={text => draft.edit(paragraph.id, text.replace(/[\r\n]+$/, "").replace(/[\r\n\t]+/g, " "), paragraph.text)} />
    </label>;
  }
  return <div className="taoffice-word-edit-surface" data-testid="taoffice-word-editor">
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
            selected={selectedBox === selection} select={() => setSelectedBox(selection)} restoreBody={restoreBody}
            firstControl={index === firstBoxPage && item === 0 ? editor : undefined} />;
        })}
      </article>;
    })}
  </div>;
}
