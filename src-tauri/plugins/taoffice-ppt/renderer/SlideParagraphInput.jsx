import { validSlideText } from "./slideText.js";
import { paragraphAlignmentCss } from "./slideParagraphAlignment.js";
import { slideColorCss, slideCssFontFamily, slideRunColor, slideRunFontFamily } from "./slideTypography.js";
import { replaceStyledSlideText, richSlideText, slideEditText, slideMark, slideRunPointSize } from "./slideTextFormat.js";
import { restoreSlideTextSelection, slideTextSelection } from "./slideTextSelection.js";

const { React } = globalThis.__taomniHost;

function paint(field, paragraph, runs, scale, typography) {
  const owner = field.ownerDocument;
  field.replaceChildren(...runs.filter(({ text }) => text).map((run) => {
    const fragment = owner.createElement("span");
    fragment.textContent = run.text;
    fragment.style.fontWeight = slideMark(paragraph, run, "bold") ? "700" : "400";
    fragment.style.fontStyle = slideMark(paragraph, run, "italic") ? "italic" : "normal";
    const family = slideCssFontFamily(slideRunFontFamily(paragraph, run, typography));
    if (family) fragment.style.fontFamily = family;
    const fill = slideRunColor(paragraph, run, typography);
    const color = fill && slideColorCss(fill.value, typography, fill.transforms);
    if (color) fragment.style.color = color;
    const decoration = [
      slideMark(paragraph, run, "underline") && "underline",
      slideMark(paragraph, run, "strike") && "line-through",
    ].filter(Boolean);
    fragment.style.textDecoration = decoration.length ? decoration.join(" ") : "none";
    const size = slideRunPointSize(paragraph, run);
    if (size) {
      fragment.dataset.pointSize = String(size);
      if (Number.isFinite(scale)) fragment.style.fontSize = size * scale + "pt";
    }
    return fragment;
  }));
}

export function SlideParagraphInput({ paragraph, value, alignment, typography, onEdit, inputRef, label, scale, textCommands, platform, onEscape }) {
  const field = React.useRef(null);
  const composing = React.useRef(null);
  const imeEscape = React.useRef(false);
  const lastRange = React.useRef(null);
  const { report, forget } = textCommands ?? {};
  const text = slideEditText(paragraph, value);
  const runs = React.useMemo(() => richSlideText(paragraph, value), [paragraph, value]);
  const setField = React.useCallback((node) => {
    field.current = node;
    if (inputRef) inputRef.current = node;
  }, [inputRef]);

  const reportSelection = React.useCallback(() => {
    const control = field.current;
    if (!control || composing.current || control.ownerDocument.activeElement !== control) return;
    const range = slideTextSelection(control);
    if (range) lastRange.current = range;
    report?.(control, paragraph, control.textContent, range);
  }, [paragraph, report]);

  React.useLayoutEffect(() => {
    if (composing.current) return;
    const control = field.current;
    const focused = control.ownerDocument.activeElement === control;
    const range = focused ? slideTextSelection(control) ?? lastRange.current : lastRange.current;
    paint(control, paragraph, runs, scale, typography);
    if (range) {
      lastRange.current = { ...range, start: Math.min(text.length, range.start), end: Math.min(text.length, range.end) };
      if (focused) restoreSlideTextSelection(control, lastRange.current);
      report?.(control, paragraph, text, lastRange.current, { updateExisting: !focused });
    }
  }, [paragraph, runs, text, report, scale, typography]);

  React.useLayoutEffect(() => {
    const control = field.current;
    const owner = control.ownerDocument;
    function filterEdit(event) {
      if (event.inputType?.startsWith("format")
        || ["insertParagraph", "insertLineBreak", "insertFromDrop", "historyUndo", "historyRedo"].includes(event.inputType)) {
        event.preventDefault();
      }
    }
    owner.addEventListener("selectionchange", reportSelection);
    control.addEventListener("beforeinput", filterEdit);
    return () => {
      owner.removeEventListener("selectionchange", reportSelection);
      control.removeEventListener("beforeinput", filterEdit);
    };
  }, [reportSelection]);
  React.useLayoutEffect(() => {
    const control = field.current;
    return () => forget?.(control);
  }, [forget]);

  function update(next, range) {
    const control = field.current;
    if (validSlideText(next) && next !== text) {
      onEdit(replaceStyledSlideText(paragraph, value, next));
      return;
    }
    paint(control, paragraph, runs, scale, typography);
    if (range) restoreSlideTextSelection(control, range);
    reportSelection();
  }

  function change(event) {
    if (composing.current || event.nativeEvent.isComposing) return;
    update(event.currentTarget.textContent.replace(/[\r\n\t]/gu, " "), slideTextSelection(event.currentTarget));
  }

  function paste(event) {
    event.preventDefault();
    if (composing.current) return;
    const control = event.currentTarget;
    const range = slideTextSelection(control);
    const insert = event.clipboardData.getData("text/plain").replace(/[\r\n\t]+/gu, " ");
    if (!range || !insert) return;
    const next = text.slice(0, range.start) + insert + text.slice(range.end);
    if (!validSlideText(next)) return;
    const caret = range.start + insert.length;
    control.textContent = next;
    restoreSlideTextSelection(control, { start: caret, end: caret });
    update(next, { start: caret, end: caret });
  }

  function keyDown(event) {
    if (composing.current || event.nativeEvent.isComposing || event.keyCode === 229) {
      if (event.key === "Escape") imeEscape.current = true;
      return;
    }
    imeEscape.current = false;
    const mod = platform === "macos" ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
    if (mod && !event.shiftKey && !event.altKey && event.key.toLowerCase() === "a") {
      event.preventDefault();
      restoreSlideTextSelection(event.currentTarget, { start: 0, end: text.length });
      reportSelection();
    } else if (event.key === "Enter") {
      event.preventDefault();
    } else if (event.key === "Escape") {
      onEscape(event);
    } else {
      textCommands?.shortcut(event, paragraph, text);
    }
  }

  return <div ref={setField} className="taoffice-ppt-paragraph-input" contentEditable role="textbox"
    aria-multiline="false" aria-label={label} data-testid="taoffice-ppt-canvas-text" spellCheck={false}
    style={{ textAlign: paragraphAlignmentCss(alignment) }}
    onFocus={reportSelection} onPointerUp={reportSelection} onInput={change} onPaste={paste}
    onKeyDown={keyDown} onKeyUp={(event) => {
      // WebKitGTK can deliver only Escape's release to an editable field.
      const consumed = imeEscape.current;
      imeEscape.current = false;
      if (event.key === "Escape" && !consumed && !composing.current && !event.nativeEvent.isComposing && event.keyCode !== 229) {
        onEscape(event);
      } else {
        reportSelection();
      }
    }} onDrop={(event) => event.preventDefault()} onCompositionStart={(event) => {
      composing.current = { value };
      report?.(event.currentTarget, paragraph, text, null);
    }} onCompositionEnd={(event) => {
      const before = composing.current;
      composing.current = null;
      if (before?.value === value) change(event);
      else update(text, slideTextSelection(event.currentTarget));
    }} />;
}
