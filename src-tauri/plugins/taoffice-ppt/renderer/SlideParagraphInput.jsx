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

export function SlideParagraphInput({ paragraph, value, alignment, typography, listMarker, onEdit, inputRef, label, scale,
  textCommands, platform, onEscape }) {
  const field = React.useRef(null);
  const marker = React.useRef(null);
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

  const { text: markerText, size, font, color, left = 0, right = 0, indent = 0 } = listMarker ?? {};
  const firstRun = runs.find((run) => run.text);
  const firstSize = firstRun && slideRunPointSize(paragraph, firstRun);
  const markerSize = size?.type === "buSzPts" && size.value !== undefined ? size.value / 100
    : size?.type === "buSzPct" && size.value !== undefined ? (firstSize ?? 12) * size.value / 100000 : firstSize;
  const fill = color ?? (firstRun && slideRunColor(paragraph, firstRun, typography));
  const markerColor = fill && slideColorCss(fill.value, typography, fill.transforms);
  const markerFont = font ?? (firstRun && slideRunFontFamily(paragraph, firstRun, typography));
  const pixelsPerEmu = Number.isFinite(scale) ? scale / 9525 : 1 / 9525;
  const paddingLeft = left * pixelsPerEmu;
  const paddingRight = right * pixelsPerEmu;
  const firstLine = indent * pixelsPerEmu;
  const textAlign = paragraphAlignmentCss(alignment);
  const markerInset = Math.max(0, paddingLeft + firstLine);
  const hanging = paddingLeft - markerInset;

  React.useLayoutEffect(() => {
    const control = field.current;
    const glyph = marker.current;
    if (!control || !glyph) return;
    function positionMarker() {
      const line = control.ownerDocument.createRange();
      line.selectNodeContents(control.firstChild ?? control);
      const first = line.getClientRects?.()[0];
      const fieldBox = control.getBoundingClientRect();
      const markerBox = glyph.getBoundingClientRect();
      const separation = Math.max(hanging, markerBox.width + 4);
      const firstX = first ? first.left - fieldBox.left : 4 + paddingLeft;
      const firstY = first ? first.bottom - fieldBox.top : 4 + markerBox.height;
      glyph.style.left = Math.max(4, firstX - separation) + "px";
      glyph.style.top = Math.max(4, firstY - markerBox.height) + "px";
    }
    positionMarker();
    const Observer = control.ownerDocument.defaultView?.ResizeObserver;
    if (!Observer) return;
    const observer = new Observer(positionMarker);
    observer.observe(control);
    observer.observe(glyph);
    return () => observer.disconnect();
  }, [markerText, hanging, paddingLeft, runs, scale, textAlign, typography]);

  const paragraphStyle = {
    textAlign,
    paddingLeft: 4 + paddingLeft,
    paddingRight: 4 + paddingRight,
    textIndent: markerText ? undefined : Math.max(-paddingLeft, firstLine),
  };

  return <div className="taoffice-ppt-edit-paragraph">
    {markerText && <span ref={marker} className="taoffice-ppt-list-marker" data-testid="taoffice-ppt-list-marker"
      data-kind={listMarker.kind} aria-hidden="true" style={{
        color: markerColor,
        fontFamily: slideCssFontFamily(markerFont),
        fontSize: markerSize !== undefined && Number.isFinite(scale) ? markerSize * scale + "pt" : undefined,
        fontWeight: firstRun && slideMark(paragraph, firstRun, "bold") ? 700 : 400,
        fontStyle: firstRun && slideMark(paragraph, firstRun, "italic") ? "italic" : "normal",
      }}>{markerText}</span>}
    <div ref={setField} className="taoffice-ppt-paragraph-input" contentEditable role="textbox"
    aria-multiline="false" aria-label={label} data-testid="taoffice-ppt-canvas-text" spellCheck={false}
    style={paragraphStyle}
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
    }} />
  </div>;
}
