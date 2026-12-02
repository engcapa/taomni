import { Bold, Italic, Strikethrough, Underline } from "lucide-react";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton.tsx";
import {
  canMarkSlideText, richSlideText, setSlideFontSize, setSlideMark, slideEditText,
  slideSelectedFontSize, slideSelectedMark,
} from "./slideTextFormat.js";
import { restoreSlideTextSelection, slideTextSelection } from "./slideTextSelection.js";

const { React } = globalThis.__taomniHost;
const fontSizes = [12, 14, 16, 18, 20, 22, 24, 28, 32, 36, 44, 54, 60];

export function useSlideFontCommands({ page, draft, active, available, busy, platform, label }) {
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
  const hintId = React.useId();
  const mac = platform === "macos";
  const ready = available && active && !busy;
  const eligible = (current) => ready && current?.field.isConnected && page.paragraphs.includes(current.paragraph)
    && current.text === slideEditText(current.paragraph, draft.edits.get(current.paragraph.id))
    && canMarkSlideText(current.paragraph, current.text, current.range);
  const enabled = eligible(selection);

  function pressed(current, mark) {
    const { paragraph, range } = current;
    return slideSelectedMark(paragraph, richSlideText(paragraph, draft.edits.get(paragraph.id)), range, mark);
  }

  function applyRuns(current, update) {
    if (!eligible(current)) return;
    const { field, paragraph, range } = current;
    const runs = richSlideText(paragraph, draft.edits.get(paragraph.id));
    draft.edit(paragraph.id, update(paragraph, runs, range), paragraph.text);
    field.focus({ preventScroll: true });
    restoreSlideTextSelection(field, range);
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

  function shortcut(event, paragraph, text) {
    if (event.defaultPrevented || event.shiftKey || event.altKey
      || !(mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey)) return;
    const mark = { b: "bold", i: "italic", u: "underline" }[event.key.toLowerCase()];
    if (!mark) return;
    event.preventDefault();
    event.stopPropagation();
    if (!event.repeat) {
      const field = event.currentTarget;
      toggle({ field, paragraph, text, range: slideTextSelection(field) }, mark);
    }
  }

  const hint = busy ? label("正在更新演示文稿…", "Updating presentation…")
    : !available ? label("当前视图无法设置文字格式。", "Text formatting is unavailable in this view.")
      : label("选择文字以设置格式。", "Select text to format.");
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
  const buttons = (
    <div className="taoffice-ppt-font">
      <div className="taoffice-ppt-font-row">
        <select className="taomni-input taoffice-ppt-font-size" data-testid="taoffice-ppt-font-size"
          aria-label={label("字号", "Font size")} aria-describedby={enabled ? undefined : hintId}
          disabled={!enabled} value={currentSize}
          onChange={(event) => changeSize(selection, Number(event.target.value))}>
          <option disabled value="">{sizeState === "mixed" ? label("混合", "Mixed") : ""}</option>
          {sizeChoices.map((size) => <option key={size} value={size}>{size}</option>)}
        </select>
        {!enabled && <span id={hintId} className="taoffice-ppt-font-hint">{hint}</span>}
      </div>
      <div className="taoffice-ppt-font-row">
        {toggleCommands.map(([mark, key, Icon, name]) =>
          <IconButton key={mark} className="taoffice-ribbon-icon taoffice-ppt-font-toggle" data-testid={"taoffice-ppt-font-" + mark}
            label={name} hint={key ? name + " (" + (mac ? "⌘" : "Ctrl+") + key.toUpperCase() + ")" : name}
            aria-keyshortcuts={key ? (mac ? "Meta+" : "Control+") + key.toUpperCase() : undefined}
            aria-pressed={enabled ? pressed(selection, mark) : false}
            aria-describedby={enabled ? undefined : hintId} disabled={!enabled}
            onPointerDown={(event) => {
              if (enabled && event.button === 0 && selection.field.ownerDocument.activeElement === selection.field) {
                event.preventDefault();
              }
            }}
            onClick={() => toggle(selection, mark)}>
            <Icon size={14} aria-hidden="true" />
          </IconButton>)}
      </div>
    </div>
  );

  return { report, forget, shortcut, buttons };
}
