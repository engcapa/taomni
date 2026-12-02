import { AlignCenter, AlignLeft, AlignRight, Bold, Italic, Strikethrough, Underline } from "lucide-react";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton.tsx";
import { slideParagraphAlignmentKey } from "./slideParagraphAlignment.js";
import {
  canMarkSlideText, richSlideText, setSlideFontSize, setSlideMark, slideEditText,
  slideSelectedFontSize, slideSelectedMark,
} from "./slideTextFormat.js";
import { restoreSlideTextSelection, slideTextSelection } from "./slideTextSelection.js";

const { React } = globalThis.__taomniHost;
const fontSizes = [12, 14, 16, 18, 20, 22, 24, 28, 32, 36, 44, 54, 60];
const alignments = [
  { value: "l", id: "left", key: "l", Icon: AlignLeft, zh: "左对齐", en: "Align left" },
  { value: "ctr", id: "center", key: "e", Icon: AlignCenter, zh: "居中", en: "Center" },
  { value: "r", id: "right", key: "r", Icon: AlignRight, zh: "右对齐", en: "Align right" },
];

export function useSlideTextCommands({ page, boxes, draft, active, available, busy, platform, label }) {
  const [selection, setSelection] = React.useState(null);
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
  const mac = platform === "macos";
  const keyHint = (name, key) => name + " (" + (mac ? "⌘" : "Ctrl+") + key.toUpperCase() + ")";
  const keyBinding = (key) => (mac ? "Meta+" : "Control+") + key.toUpperCase();
  const ready = available && active && !busy;
  const eligible = (current) => ready && current?.range && current.field.isConnected && page.paragraphs.includes(current.paragraph)
    && current.text === slideEditText(current.paragraph, draft.edits.get(current.paragraph.id));
  const fontEligible = (current) => eligible(current) && canMarkSlideText(current.paragraph, current.text, current.range);
  const enabled = fontEligible(selection);
  const alignmentEnabled = Boolean(eligible(selection));
  const originalAlignment = (paragraph) => boxes.find(({ id }) => id === paragraph.shapeId)
    ?.paragraphAlignments?.get(paragraph.id) ?? paragraph.properties?.alignment ?? "l";
  const selectedAlignment = alignmentEnabled && (draft.edits.get(slideParagraphAlignmentKey(selection.paragraph.id))
    ?? originalAlignment(selection.paragraph));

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

  function changeAlignment(current, alignment) {
    if (!eligible(current)) return;
    const { paragraph } = current;
    draft.edit(slideParagraphAlignmentKey(paragraph.id), alignment, originalAlignment(paragraph));
    restoreSelection(current);
  }

  function shortcut(event, paragraph, text) {
    if (event.defaultPrevented || event.shiftKey || event.altKey
      || !(mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey)) return;
    const key = event.key.toLowerCase();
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
  const sizeState = enabled
    ? slideSelectedFontSize(selection.paragraph, richSlideText(selection.paragraph, draft.edits.get(selection.paragraph.id)), selection.range)
    : null;
  const currentSize = sizeState == null || sizeState === "mixed" ? "" : String(sizeState);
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
        <select className="taomni-input taoffice-ppt-font-size" data-testid="taoffice-ppt-font-size"
          aria-label={label("字号", "Font size")} aria-describedby={enabled ? undefined : fontHintId}
          disabled={!enabled} value={currentSize}
          onChange={(event) => changeSize(selection, Number(event.target.value))}>
          <option disabled value="">{sizeState === "mixed" ? label("混合", "Mixed") : ""}</option>
          {sizeChoices.map((size) => <option key={size} value={size}>{size}</option>)}
        </select>
        {!enabled && <span id={fontHintId} className="taoffice-ppt-format-hint taoffice-ppt-font-hint">
          {unavailable || label("选择文字以设置格式。", "Select text to format.")}
        </span>}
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
      </div>
    </div>
  );

  const alignmentButtons = (
    <div className="taoffice-ppt-font">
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

  return { report, forget, shortcut, fontButtons, alignmentButtons };
}
