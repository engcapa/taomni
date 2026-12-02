import { Bold, Italic } from "lucide-react";
import { IconButton } from "../../../crates/taomni-plugin-api/frontend/ui/IconButton.tsx";
import { canMarkSlideText, richSlideText, setSlideMark, slideEditText, slideSelectedMark } from "./slideTextFormat.js";
import { restoreSlideTextSelection, slideTextSelection } from "./slideTextSelection.js";

const { React } = globalThis.__taomniHost;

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

  function toggle(current, mark) {
    if (!eligible(current)) return;
    const { field, paragraph, range } = current;
    const runs = richSlideText(paragraph, draft.edits.get(paragraph.id));
    const next = slideSelectedMark(paragraph, runs, range, mark) !== true;
    draft.edit(paragraph.id, setSlideMark(paragraph, runs, range, mark, next), paragraph.text);
    field.focus({ preventScroll: true });
    restoreSlideTextSelection(field, range);
  }

  function shortcut(event, paragraph, text) {
    if (event.defaultPrevented || event.shiftKey || event.altKey
      || !(mac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey)) return;
    const mark = { b: "bold", i: "italic" }[event.key.toLowerCase()];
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
  const buttons = (
    <>
      {[["bold", "b", Bold, label("加粗", "Bold")], ["italic", "i", Italic, label("斜体", "Italic")]].map(([mark, key, Icon, name]) =>
        <IconButton key={mark} className="taoffice-ribbon-icon taoffice-ppt-font-toggle" data-testid={"taoffice-ppt-font-" + mark}
          label={name} hint={name + " (" + (mac ? "⌘" : "Ctrl+") + key.toUpperCase() + ")"}
          aria-keyshortcuts={(mac ? "Meta+" : "Control+") + key.toUpperCase()}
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
      {!enabled && <span id={hintId} className="taoffice-ppt-font-hint">{hint}</span>}
    </>
  );

  return { report, forget, shortcut, buttons };
}
