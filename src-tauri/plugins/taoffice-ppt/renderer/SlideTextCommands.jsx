import { AlignCenter, AlignLeft, AlignRight, Bold, Italic, List, ListOrdered, Strikethrough, Underline } from "lucide-react";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton.tsx";
import { slideParagraphAlignmentKey } from "./slideParagraphAlignment.js";
import { slideParagraphListEdit, slideParagraphListKey } from "./slideParagraphList.js";
import {
  canMarkSlideText, richSlideText, setSlideFontColor, setSlideFontFamily, setSlideFontSize,
  setSlideMark, slideEditText, slideSelectedFontColor, slideSelectedFontFamily, slideSelectedFontSize, slideSelectedMark,
} from "./slideTextFormat.js";
import { restoreSlideTextSelection, slideTextSelection } from "./slideTextSelection.js";
import { defaultSlideFontColor, SlideFontColor } from "./SlideFontColor.jsx";

const { React } = globalThis.__taomniHost;
const fontSizes = [12, 14, 16, 18, 20, 22, 24, 28, 32, 36, 44, 54, 60];
const fontFamilies = ["Aptos", "Arial", "Calibri", "Cambria", "Courier New", "Times New Roman", "Microsoft YaHei", "SimSun", "KaiTi"];
const localizedFonts = new Map([["Microsoft YaHei", "微软雅黑"], ["SimSun", "宋体"], ["KaiTi", "楷体"]]);
const alignments = [
  { value: "l", id: "left", key: "l", Icon: AlignLeft, zh: "左对齐", en: "Align left" },
  { value: "ctr", id: "center", key: "e", Icon: AlignCenter, zh: "居中", en: "Center" },
  { value: "r", id: "right", key: "r", Icon: AlignRight, zh: "右对齐", en: "Align right" },
];
const listCommands = [
  { kind: "bullet", id: "bullets", Icon: List, zh: "项目符号", en: "Bullets" },
  { kind: "number", id: "numbering", Icon: ListOrdered, zh: "编号", en: "Numbering" },
];

export function useSlideTextCommands({ page, boxes, draft, active, available, busy, platform, label }) {
  const [selection, setSelection] = React.useState(null);
  const [lastColor, setLastColor] = React.useState(defaultSlideFontColor);
  const report = React.useCallback((field, paragraph, text, range, { updateExisting = false } = {}) => {
    setSelection((previous) => {
      if (updateExisting && previous?.field !== field) return previous;
      if (previous?.field === field && previous.paragraph === paragraph && previous.text === text
        && previous.range?.start === range?.start && previous.range?.end === range?.end
        && previous.range?.backward === range?.backward) return previous;
      return { field, paragraph, text, range };
    });
  }, []);
  const forget = React.useCallback((field) => {
    setSelection((previous) => previous?.field === field ? null : previous);
  }, []);
  const fontHintId = React.useId();
  const alignmentHintId = React.useId();
  const colorMenuId = React.useId();
  const ownsFocus = React.useCallback((target) => {
    const menu = target.closest?.('[data-testid="taoffice-ppt-font-color-menu"]');
    return menu?.id === colorMenuId || menu?.querySelector("[data-ppt-text-popup]")?.dataset.pptTextPopup === colorMenuId;
  }, [colorMenuId]);
  const mac = platform === "macos";
  const keyHint = (name, key) => name + " (" + (mac ? "⌘" : "Ctrl+") + key.toUpperCase() + ")";
  const keyBinding = (key) => (mac ? "Meta+" : "Control+") + key.toUpperCase();
  const ready = available && active && !busy;
  const eligible = (current) => ready && current?.range && current.field.isConnected && page.paragraphs.includes(current.paragraph)
    && current.text === slideEditText(current.paragraph, draft.edits.get(current.paragraph.id));
  const fontEligible = (current) => eligible(current) && canMarkSlideText(current.paragraph, current.text, current.range);
  const enabled = fontEligible(selection);
  const alignmentEnabled = Boolean(eligible(selection));
  const originalStyle = (paragraph) => boxes.find(({ id }) => id === paragraph.shapeId)?.paragraphStyles?.get(paragraph.id);
  const originalAlignment = (paragraph) => originalStyle(paragraph)?.alignment ?? paragraph.properties?.alignment ?? "l";
  const selectedAlignment = alignmentEnabled && (draft.edits.get(slideParagraphAlignmentKey(selection.paragraph.id))
    ?? originalAlignment(selection.paragraph));
  const listKind = (paragraph) => draft.edits.get(slideParagraphListKey(paragraph.id))?.kind ?? originalStyle(paragraph)?.list?.kind ?? "none";
  const selectedList = alignmentEnabled && listKind(selection.paragraph);

  function keepSelection(event) {
    const field = selection?.field;
    if (event.button === 0 && field && field.ownerDocument.activeElement === field) event.preventDefault();
  }

  function restoreSelection({ field, range }) {
    field.focus({ preventScroll: true });
    restoreSlideTextSelection(field, range);
  }

  function pressed(current, mark) {
    const { paragraph, range } = current;
    return slideSelectedMark(paragraph, richSlideText(paragraph, draft.edits.get(paragraph.id)), range, mark);
  }

  function applyRuns(current, update) {
    if (!fontEligible(current)) return;
    const { paragraph, range } = current;
    const runs = richSlideText(paragraph, draft.edits.get(paragraph.id));
    draft.edit(paragraph.id, update(paragraph, runs, range), paragraph.text);
    restoreSelection(current);
  }

  function toggle(current, mark) {
    applyRuns(current, (paragraph, runs, range) => {
      const next = slideSelectedMark(paragraph, runs, range, mark) !== true;
      return setSlideMark(paragraph, runs, range, mark, next);
    });
  }

  function changeSize(current, sizePt) {
    if (!Number.isFinite(sizePt) || sizePt <= 0) return;
    applyRuns(current, (paragraph, runs, range) => setSlideFontSize(paragraph, runs, range, sizePt));
  }

  function changeFamily(current, family) {
    applyRuns(current, (paragraph, runs, range) => setSlideFontFamily(paragraph, runs, range, family, originalStyle(paragraph)?.typography));
  }

  function changeColor(current, color) {
    applyRuns(current, (paragraph, runs, range) => setSlideFontColor(paragraph, runs, range, color, originalStyle(paragraph)?.typography));
  }

  function changeAlignment(current, alignment) {
    if (!eligible(current)) return;
    const { paragraph } = current;
    draft.edit(slideParagraphAlignmentKey(paragraph.id), alignment, originalAlignment(paragraph));
    restoreSelection(current);
  }

  function changeList(current, command) {
    if (!eligible(current)) return;
    const { paragraph } = current;
    const original = originalStyle(paragraph)?.list;
    const kind = listKind(paragraph) === command ? "none" : command;
    const key = slideParagraphListKey(paragraph.id);
    draft.edit(key, kind === (original?.kind ?? "none") ? undefined : slideParagraphListEdit(original, kind), undefined);
    restoreSelection(current);
  }

  function shortcut(event, paragraph, text) {
    if (event.shiftKey || event.altKey
      || !(mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey)) return;
    const key = event.key.toLowerCase();
    // The desktop prevents reload in capture while allowing commands to reach the active document.
    if (event.defaultPrevented && key !== "r") return;
    const mark = { b: "bold", i: "italic", u: "underline" }[key];
    const alignment = alignments.find((command) => command.key === key);
    if (!mark && !alignment) return;
    const field = event.currentTarget;
    const current = { field, paragraph, text, range: slideTextSelection(field) };
    if (alignment && !eligible(current)) return;
    event.preventDefault();
    event.stopPropagation();
    if (event.repeat) return;
    if (alignment) changeAlignment(current, alignment.value);
    else toggle(current, mark);
  }

  const unavailable = busy ? label("正在更新演示文稿…", "Updating presentation…")
    : !available ? label("当前视图无法设置文字格式。", "Text formatting is unavailable in this view.") : "";
  const typography = enabled ? originalStyle(selection.paragraph)?.typography : undefined;
  const selectedRuns = enabled ? richSlideText(selection.paragraph, draft.edits.get(selection.paragraph.id)) : [];
  const selectionValue = (read) => enabled ? read(selection.paragraph, selectedRuns, selection.range, typography) : null;
  const sizeState = selectionValue(slideSelectedFontSize);
  const familyState = selectionValue(slideSelectedFontFamily);
  const colorState = selectionValue(slideSelectedFontColor);
  const currentSize = sizeState == null || sizeState === "mixed" ? "" : String(sizeState);
  const currentFamily = familyState == null || familyState === "mixed" ? "" : familyState;
  const familyChoices = currentFamily && !fontFamilies.includes(currentFamily) ? [currentFamily, ...fontFamilies] : fontFamilies;
  const sizeChoices = typeof sizeState === "number" && !fontSizes.includes(sizeState) ? [sizeState, ...fontSizes] : fontSizes;
  const toggleCommands = [
    ["bold", "b", Bold, label("加粗", "Bold")],
    ["italic", "i", Italic, label("斜体", "Italic")],
    ["underline", "u", Underline, label("下划线", "Underline")],
    ["strike", null, Strikethrough, label("删除线", "Strikethrough")],
  ];
  const fontButtons = (
    <div className="taoffice-ppt-font">
      <div className="taoffice-ppt-font-row">
        <select className="taomni-input taoffice-ppt-font-family" data-testid="taoffice-ppt-font-family"
          aria-label={label("字体名称", "Font name")} aria-describedby={enabled ? undefined : fontHintId}
          disabled={!enabled} value={currentFamily} onChange={(event) => changeFamily(selection, event.target.value)}>
          <option disabled value="">{familyState === "mixed" ? label("混合", "Mixed") : ""}</option>
          {familyChoices.map((family) => <option key={family} value={family}>{label(localizedFonts.get(family) ?? family, family)}</option>)}
        </select>
        <select className="taomni-input taoffice-ppt-font-size" data-testid="taoffice-ppt-font-size"
          aria-label={label("字号", "Font size")} aria-describedby={enabled ? undefined : fontHintId}
          disabled={!enabled} value={currentSize}
          onChange={(event) => changeSize(selection, Number(event.target.value))}>
          <option disabled value="">{sizeState === "mixed" ? label("混合", "Mixed") : ""}</option>
          {sizeChoices.map((size) => <option key={size} value={size}>{size}</option>)}
        </select>
      </div>
      <div className="taoffice-ppt-font-row">
        {toggleCommands.map(([mark, key, Icon, name]) =>
          <IconButton key={mark} className="taoffice-ribbon-icon taoffice-ppt-format-toggle taoffice-ppt-font-toggle"
            data-testid={"taoffice-ppt-font-" + mark}
            label={name} hint={key ? keyHint(name, key) : name}
            aria-keyshortcuts={key ? keyBinding(key) : undefined}
            aria-pressed={enabled ? pressed(selection, mark) : false}
            aria-describedby={enabled ? undefined : fontHintId} disabled={!enabled}
            onPointerDown={keepSelection}
            onClick={() => toggle(selection, mark)}>
            <Icon size={14} aria-hidden="true" />
          </IconButton>)}
        <SlideFontColor id={colorMenuId} label={label} selection={selection} enabled={enabled}
          typography={typography} selectedColor={colorState} hintId={fontHintId} keepSelection={keepSelection}
          apply={changeColor} lastColor={lastColor} setLastColor={setLastColor} />
      </div>
      {!enabled && <span id={fontHintId} className="taoffice-ppt-format-hint taoffice-ppt-font-hint">
        {unavailable || label("选择文字以设置格式。", "Select text to format.")}
      </span>}
    </div>
  );

  const paragraphButtons = (
    <div className="taoffice-ppt-font">
      <div className="taoffice-ppt-font-row">
        {listCommands.map(({ kind, id, Icon, zh, en }) =>
          <IconButton key={id} className="taoffice-ribbon-icon taoffice-ppt-format-toggle"
            data-testid={"taoffice-ppt-paragraph-" + id} label={label(zh, en)} aria-pressed={selectedList === kind}
            aria-describedby={alignmentEnabled ? undefined : alignmentHintId} disabled={!alignmentEnabled}
            onPointerDown={keepSelection} onClick={() => changeList(selection, kind)}>
            <Icon size={14} aria-hidden="true" />
          </IconButton>)}
      </div>
      <div className="taoffice-ppt-font-row">
        {alignments.map(({ value, id, key, Icon, zh, en }) => {
          const name = label(zh, en);
          return <IconButton key={id} className="taoffice-ribbon-icon taoffice-ppt-format-toggle"
            data-testid={"taoffice-ppt-paragraph-align-" + id} label={name} hint={keyHint(name, key)}
            aria-keyshortcuts={keyBinding(key)} aria-pressed={selectedAlignment === value}
            aria-describedby={alignmentEnabled ? undefined : alignmentHintId} disabled={!alignmentEnabled}
            onPointerDown={keepSelection} onClick={() => changeAlignment(selection, value)}>
            <Icon size={14} aria-hidden="true" />
          </IconButton>;
        })}
      </div>
      {!alignmentEnabled && <span id={alignmentHintId} className="taoffice-ppt-format-hint">
        {unavailable || label("将光标置于文本框段落。", "Place the caret in a text box paragraph.")}
      </span>}
    </div>
  );

  return { report, forget, shortcut, ownsFocus, fontButtons, paragraphButtons };
}
