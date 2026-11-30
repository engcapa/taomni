import { Bold, Italic, Underline } from "lucide-react";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton";
import { editWordParagraphMarks } from "./docxPackage.js";
import { wordParagraphStyleId, wordSelectedMark, wordStyleCatalog } from "./wordParagraphMarks.js";

const { React } = globalThis.__taomniHost;
const marks = [
  { key: "b", mark: "bold", zh: "加粗", en: "Bold", Icon: Bold },
  { key: "i", mark: "italic", zh: "斜体", en: "Italic", Icon: Italic },
  { key: "u", mark: "underline", zh: "下划线", en: "Underline", Icon: Underline },
];

export function useWordFormattingRibbon({ document, model, draft, engine, editing, platform, label }) {
  const [selection, setSelection] = React.useState(null);
  const [failure, setFailure] = React.useState(false);
  const explanation = React.useId();
  const catalog = React.useMemo(() => wordStyleCatalog(document.parts["word/styles.xml"], model), [document, model]);
  const selected = document.paragraphs.find((paragraph) => paragraph.index === selection?.index);
  const target = editing && selected && !selected.revisions ? selection : null;
  const style = target && wordParagraphStyleId(model, catalog, target.index);
  const styleOptions = [
    [catalog.normal, label("正文", "Normal")],
    ["Heading1", label("标题 1", "Heading 1")],
    ["Heading2", label("标题 2", "Heading 2")],
    ["Quote", label("引用", "Quote")],
  ].filter(([id], index) => index === 0 || catalog.paragraphStyles.includes(id));

  function apply(operation) {
    try {
      const previous = draft.edits;
      const next = editWordParagraphMarks(document, previous, operation);
      if (next && draft.replaceEdits(next)) {
        engine.prepare(document, previous, operation, next);
        setFailure(false);
        return;
      }
    } catch {
      setFailure(true);
      return;
    }
    setFailure(true);
  }

  function toggle(mark, range = target) {
    if (!range) return false;
    const current = wordSelectedMark(document, model, catalog, draft.edits, range, mark);
    if (current === null) return false;
    apply({ ...range, mark, enabled: current !== true });
    return true;
  }

  const fontGroup = {
    label: label("字体", "Font"),
    content: <>
      {marks.map(({ mark, key, zh, en, Icon }) => {
        const title = label(zh, en);
        const state = target && wordSelectedMark(document, model, catalog, draft.edits, target, mark);
        return <IconButton key={mark} className="taoffice-ribbon-icon" label={title}
          hint={title + (platform === "macos" ? ` (⌘${key.toUpperCase()})` : ` (Ctrl+${key.toUpperCase()})`)}
          disabled={state == null} aria-pressed={state ?? false} data-testid={`taoffice-word-${mark}`}
          aria-describedby={state == null ? explanation : undefined}
          onClick={() => toggle(mark)}><Icon size={15} aria-hidden="true" /></IconButton>;
      })}
      <span className="sr-only" id={explanation}>
        {label("在文档编辑视图中选择正文或表格文字以更改格式。", "Select body or table text in the editor to change character formatting.")}
      </span>
    </>,
  };
  const styleGroup = {
    label: label("样式", "Styles"),
    content: <select className="taomni-input taoffice-word-paragraph-style" data-testid="taoffice-word-paragraph-style"
      aria-label={label("段落样式", "Paragraph style")} aria-describedby={explanation} disabled={!target}
      value={style == null ? catalog.normal : style}
      onChange={(event) => apply({ index: target.index, styleId: event.target.value })}>
      {style && !styleOptions.some(([id]) => id === style) && <option value={style} disabled>{style}</option>}
      {styleOptions.map(([id, name]) => <option key={id} value={id}>{name}</option>)}
    </select>,
  };

  function keyboard(event) {
    const mod = platform === "macos" ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
    if (event.defaultPrevented || !editing || !mod || event.altKey || event.shiftKey || !event.target.matches?.("textarea[data-word-paragraph]")) return false;
    const command = marks.find(({ key }) => key === event.key.toLowerCase());
    if (!command) return false;
    const field = event.target;
    const range = { index: Number(field.dataset.wordParagraph), start: field.selectionStart, end: field.selectionEnd };
    if (!toggle(command.mark, range)) return false;
    event.preventDefault();
    event.stopPropagation();
    return true;
  }

  return {
    catalog, groups: [fontGroup, styleGroup], keyboard, failure,
    select(range) {
      setSelection(range);
      setFailure(false);
    },
  };
}
