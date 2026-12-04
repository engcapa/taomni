import { AlignCenter, AlignJustify, AlignLeft, AlignRight, Bold, Italic, Strikethrough, Underline } from "lucide-react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { wordCharacterStyle } from "./wordTypography.js";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton";
import { editWordParagraphMarks } from "./docxPackage.js";
import { alignmentKey } from "./wordFormatting.js";
import { wordParagraphAlignment, wordParagraphStyleId, wordSelectedMark, wordStyleCatalog, wordStylePreview } from "./wordParagraphMarks.js";
import { WORD_PARAGRAPH_EDITOR, wordParagraphSelection } from "./wordParagraphSelection.js";

const { React } = globalThis.__taomniHost;
const marks = [
  { key: "b", mark: "bold", zh: "加粗", en: "Bold", Icon: Bold },
  { key: "i", mark: "italic", zh: "斜体", en: "Italic", Icon: Italic },
  { key: "u", mark: "underline", zh: "下划线", en: "Underline", Icon: Underline },
  { mark: "strike", zh: "删除线", en: "Strikethrough", Icon: Strikethrough },
];
const alignments = [
  { key: "l", value: "left", zh: "左对齐", en: "Align left", Icon: AlignLeft },
  { key: "e", value: "center", zh: "居中", en: "Center", Icon: AlignCenter },
  { key: "r", value: "right", zh: "右对齐", en: "Align right", Icon: AlignRight },
  { key: "j", value: "both", zh: "两端对齐", en: "Justify", Icon: AlignJustify },
];
const fontFamilies = ["Aptos", "Calibri", "Cambria", "Arial", "Times New Roman", "Courier New", "Microsoft YaHei", "SimSun", "KaiTi"];
const fontSizes = [8, 9, 10, 11, 12, 14, 16, 18, 24, 36];
const chineseFontNames = { "Microsoft YaHei": "微软雅黑", "SimSun": "宋体", "KaiTi": "楷体" };
const fontColors = ["auto", "#1F2937", "#D9363E", "#C25E00", "#1E7B45", "#1D4ED8", "#6D28D9"];
const colorLabels = {
  auto: ["自动", "Automatic"],
  "#1F2937": ["深灰", "Charcoal"],
  "#D9363E": ["红色", "Red"],
  "#C25E00": ["橙色", "Orange"],
  "#1E7B45": ["绿色", "Green"],
  "#1D4ED8": ["蓝色", "Blue"],
  "#6D28D9": ["紫色", "Purple"],
};

export function useWordFormattingRibbon({ document, model, draft, engine, editing, platform, label }) {
  const [selection, setSelection] = React.useState(null);
  const [failure, setFailure] = React.useState(false);
  const explanation = React.useId();
  const paragraphExplanation = React.useId();
  const catalog = React.useMemo(() => wordStyleCatalog(document.parts["word/styles.xml"], model, document.parts), [document, model]);
  const selected = document.paragraphs.find((paragraph) => paragraph.index === selection?.index);
  const target = editing && selected && !selected.revisions ? selection : null;
  const baselineAlignment = target && wordParagraphAlignment(model, catalog, target.index);
  const alignment = target && (draft.edits.get(alignmentKey(target.index)) ?? baselineAlignment);
  const style = target && wordParagraphStyleId(model, catalog, target.index);
  const styleOptions = [
    [catalog.normal, label("正文", "Normal")],
    ["Heading1", label("标题 1", "Heading 1")],
    ["Heading2", label("标题 2", "Heading 2")],
    ["Quote", label("引用", "Quote")],
  ].filter(([id], index) => index === 0 || catalog.paragraphStyles.includes(id));
  const galleryStyles = styleOptions.slice(0, 3);
  const knownStyles = new Map(styleOptions);
  const allStyles = [...new Set([catalog.normal, ...catalog.paragraphStyles])];
  const commandPrefix = platform === "macos" ? "⌘" : "Ctrl+";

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

  function align(value, index) {
    const original = wordParagraphAlignment(model, catalog, index);
    draft.edit(alignmentKey(index), value, original);
  }

  function fontSelect(mark, title, presets, testId, optionLabel = String) {
    const state = target && wordSelectedMark(document, model, catalog, draft.edits, target, mark);
    const current = state == null || state === "mixed" ? "" : state;
    const choices = current !== "" && !presets.includes(current) ? [current, ...presets] : presets;
    return <select className="taomni-input" data-testid={testId} value={current}
      aria-label={title} disabled={state == null} aria-describedby={explanation}
      onChange={(event) => {
        const value = mark === "fontSizePt" ? Number(event.target.value) : event.target.value;
        apply({ ...target, mark, value });
      }}>
      <option disabled value="">{state === "mixed" ? label("混合", "Mixed") : ""}</option>
      {choices.map((value) => <option key={value} value={value}>{optionLabel(value)}</option>)}
    </select>;
  }

  const fontGroup = {
    label: label("字体", "Font"),
    content: <div className="taoffice-word-font">
      <div>
        {fontSelect("fontFamily", label("字体名称", "Font name"), fontFamilies, "taoffice-word-font-family",
          (name) => label(Object.hasOwn(chineseFontNames, name) ? chineseFontNames[name] : name, name))}
        {fontSelect("fontSizePt", label("字号", "Font size"), fontSizes, "taoffice-word-font-size")}
      </div>
      <div>
        {marks.map(({ mark, key, zh, en, Icon }) => {
          const title = label(zh, en);
          const state = target && wordSelectedMark(document, model, catalog, draft.edits, target, mark);
          return <IconButton key={mark} className="taoffice-ribbon-icon" label={title}
            hint={key ? `${title} (${commandPrefix}${key.toUpperCase()})` : title}
            disabled={state == null} aria-pressed={state ?? false} data-testid={`taoffice-word-${mark}`}
            aria-describedby={state == null ? explanation : undefined}
            onClick={() => toggle(mark)}><Icon size={15} aria-hidden="true" /></IconButton>;
        })}
        {fontSelect("color", label("字体颜色", "Font color"), fontColors, "taoffice-word-font-color",
          (value) => Object.hasOwn(colorLabels, value) ? label(...colorLabels[value]) : value)}
      </div>
      <span className="sr-only" id={explanation}>
        {label("在文档编辑视图中选择正文或表格文字以更改格式。", "Select body or table text in the editor to change character formatting.")}
      </span>
    </div>,
  };
  const paragraphGroup = {
    label: label("段落", "Paragraph"),
    content: <>
      {alignments.map(({ key, value, zh, en, Icon }) => {
        const title = label(zh, en);
        return <IconButton key={value} className="taoffice-ribbon-icon" label={title}
          hint={`${title} (${commandPrefix}${key.toUpperCase()})`}
          aria-keyshortcuts={`${platform === "macos" ? "Meta" : "Control"}+${key.toUpperCase()}`}
          disabled={!target} aria-pressed={alignment === value} data-testid={`taoffice-word-align-${value}`}
          aria-describedby={!target ? paragraphExplanation : undefined}
          onClick={() => align(value, target.index)}><Icon size={15} aria-hidden="true" /></IconButton>;
      })}
      <span id={paragraphExplanation} className="sr-only">
        {label("将光标放入可编辑段落来更改对齐方式。", "Place the caret in an editable paragraph to change its alignment.")}
      </span>
    </>,
  };
  const styleGroup = {
    label: label("样式", "Styles"),
    content: <div className="taoffice-word-style-gallery" role="group" aria-label={label("样式库", "Style gallery")}
      data-testid="taoffice-word-style-gallery">
      {galleryStyles.map(([id, name]) => {
        const preview = wordCharacterStyle(wordStylePreview(model, catalog, id, name));
        return <Button key={id} variant="ghost" disabled={!target} aria-pressed={style === id}
          data-word-style-choice={id} onClick={() => { if (style !== id) apply({ index: target.index, styleId: id }); }}>
          <span style={preview}>{name}</span>
        </Button>;
      })}
      <select className="taomni-input taoffice-word-paragraph-style" data-testid="taoffice-word-paragraph-style"
        aria-label={label("全部段落样式", "All paragraph styles")} aria-describedby={paragraphExplanation} disabled={!target}
        value={style ?? catalog.normal} onChange={(event) => apply({ index: target.index, styleId: event.target.value })}>
        {style && !allStyles.includes(style) && <option value={style} disabled>{style}</option>}
        {allStyles.map(id => <option key={id} value={id}>{knownStyles.get(id) ?? catalog.styleNames.get(id)}</option>)}
      </select>
    </div>,
  };

  function keyboard(event) {
    const mod = platform === "macos" ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
    if (event.defaultPrevented || !editing || !mod || event.altKey || event.shiftKey || !event.target.matches?.(WORD_PARAGRAPH_EDITOR)) return false;
    const field = event.target;
    if (field.readOnly) return false;
    const index = Number(field.dataset.wordParagraph);
    const key = event.key.toLowerCase();
    const paragraph = alignments.find((command) => command.key === key);
    const character = marks.find((command) => command.key && command.key === key);
    if (paragraph) align(paragraph.value, index);
    else {
      const range = wordParagraphSelection(field);
      if (!character || !range || !toggle(character.mark, { index, ...range })) return false;
    }
    event.preventDefault();
    event.stopPropagation();
    return true;
  }

  function markState(mark, range = target) {
    if (!editing || !range) return null;
    return wordSelectedMark(document, model, catalog, draft.edits, range, mark);
  }

  function paragraphAlignment(index) {
    if (index == null) return undefined;
    const baseline = wordParagraphAlignment(model, catalog, index);
    return draft.edits.get(alignmentKey(index)) ?? baseline;
  }

  return {
    catalog, groups: [fontGroup, paragraphGroup, styleGroup], keyboard, failure,
    toggle, align, markState, paragraphAlignment,
    select(range) {
      setSelection(range);
      setFailure(false);
    },
  };
}
