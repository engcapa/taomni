import { editedPictureOffsets } from "./wordPictures.js";
import { renderWordParagraph, normalizeWordParagraphInput, wordParagraphPaste } from "./wordParagraphDom.js";
import { setWordParagraphSelection, wordParagraphSelection } from "./wordParagraphSelection.js";
import { wordMarkedRuns } from "./wordParagraphMarks.js";
import { wordCharacterStyle } from "./wordTypography.js";
import { validWordText } from "./wordXml.js";

const { React } = globalThis.__taomniHost;

export function WordParagraphEditor({ docx, model, styleCatalog, paragraph, styleId, value, paragraphStyle, heading,
  matches, activeMatch, pictures, platform, inputRef, name, onFocus, onSelect, onStructure, onEdit, onClipboardText, onRangeComposition }) {
  const field = React.useRef(null);
  const composition = React.useRef(null);
  const lastRange = React.useRef(null);
  const latest = React.useRef(null);
  const published = React.useRef(null);
  latest.current = { docx, onSelect };
  const runs = React.useMemo(() => wordMarkedRuns(model, styleCatalog, paragraph, value),
    [model, styleCatalog, paragraph, value]);
  const placedPictures = React.useMemo(() => editedPictureOffsets(pictures, paragraph, value), [pictures, paragraph, value]);
  const first = runs[0]?.marks;
  const mixed = first && runs.some(({ marks }) => Object.keys(first).some((mark) => marks[mark] !== first[mark]));
  const characterStyle = first && wordCharacterStyle(mixed ? { fontFamily: first.fontFamily, fontSizePt: first.fontSizePt } : first);

  const selected = React.useCallback(() => {
    const control = field.current;
    if (!control || control.ownerDocument.activeElement !== control || composition.current) return;
    const range = wordParagraphSelection(control);
    if (!range) return;
    lastRange.current = range;
    const text = control.textContent;
    const { docx: currentDocx, onSelect: notify } = latest.current;
    const previous = published.current;
    if (previous?.docx === currentDocx && previous.text === text
      && previous.start === range.start && previous.end === range.end && previous.direction === range.direction) return;
    published.current = { docx: currentDocx, text, ...range };
    notify(range, text);
  }, []);

  const setField = React.useCallback((node) => {
    field.current = node;
    if (inputRef) inputRef.current = node;
  }, [inputRef]);

  React.useLayoutEffect(() => {
    const control = field.current;
    if (composition.current) return;
    // The browser owns the live selection and IME preedit inside this field.
    const range = control.ownerDocument.activeElement === control && wordParagraphSelection(control);
    paint(control, value, runs, range);
    selected();
  }, [value, runs, matches, activeMatch, selected, placedPictures]);

  function focus(event) {
    const control = event.currentTarget;
    published.current = null;
    control.ownerDocument.addEventListener("selectionchange", selected);
    onFocus();
    const incomingRange = wordParagraphSelection(control);
    // Editing commands can set a selection before moving focus into this field.
    if (!control.hasAttribute("data-pointer-focus") && (!incomingRange || incomingRange.start === incomingRange.end)) {
      const { start = 0, end = start, direction } = lastRange.current ?? {};
      setWordParagraphSelection(control, Math.min(start, value.length), Math.min(end, value.length), direction);
    }
    selected();
  }

  function blur(event) {
    const control = event.currentTarget;
    delete control.dataset.pointerFocus;
    control.ownerDocument.removeEventListener("selectionchange", selected);
  }

  function endPointerSelection(event) {
    const control = event.currentTarget;
    if (control.ownerDocument.activeElement === control) selected();
    else delete control.dataset.pointerFocus;
  }

  function paint(control, text, textRuns, range) {
    renderWordParagraph(control, text, textRuns, matches, activeMatch, placedPictures);
    if (range) {
      setWordParagraphSelection(control, Math.min(range.start, text.length), Math.min(range.end, text.length), range.direction);
    }
  }

  function edit(next, range) {
    if (!validWordText(next)) {
      paint(field.current, value, runs, range);
    } else if (next !== value) {
      onEdit(next);
    } else {
      paint(field.current, value, runs, range);
    }
    selected();
  }

  function change(event) {
    if (composition.current || event.nativeEvent.isComposing) return;
    const range = wordParagraphSelection(event.currentTarget);
    edit(normalizeWordParagraphInput(event.currentTarget.textContent), range);
  }

  function commitComposition(event) {
    const pending = composition.current;
    composition.current = null;
    if (!pending) return;
    const control = event.currentTarget;
    const range = wordParagraphSelection(control);
    if (pending.value !== value || onRangeComposition?.(event.data)) {
      paint(control, value, runs, range);
      selected();
      return;
    }
    edit(normalizeWordParagraphInput(control.textContent), range);
  }

  function paste(event) {
    event.preventDefault();
    if (composition.current) return;
    const control = event.currentTarget;
    const range = wordParagraphSelection(control);
    if (!range) return;
    const input = event.clipboardData.getData("text/plain");
    if (!input) return;
    const { next, caret } = wordParagraphPaste(value, range, input);
    if (!validWordText(next)) return;
    control.textContent = next;
    setWordParagraphSelection(control, caret);
    edit(next, { start: caret, end: caret });
  }

  function key(event) {
    const control = event.currentTarget;
    if (composition.current || event.nativeEvent.isComposing || event.keyCode === 229) return;
    delete control.dataset.pointerFocus;
    const mod = platform === "macos" ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
    if (mod && !event.altKey && !event.shiftKey && event.key.toLowerCase() === "a") {
      event.preventDefault();
      setWordParagraphSelection(control, 0, value.length);
      selected();
      return;
    }
    onStructure(event, wordParagraphSelection(control));
  }

  React.useEffect(() => {
    const control = field.current;
    const owner = control.ownerDocument;
    function filterBrowserEdit(event) {
      const { inputType } = event;
      if (inputType?.startsWith("format") || ["insertParagraph", "insertLineBreak", "insertFromDrop", "historyUndo", "historyRedo"].includes(inputType)) {
        event.preventDefault();
      }
    }
    control.addEventListener("beforeinput", filterBrowserEdit);
    return () => {
      owner.removeEventListener("selectionchange", selected);
      control.removeEventListener("beforeinput", filterBrowserEdit);
    };
  }, [selected]);

  function recordClipboardSelection(event) {
    const range = wordParagraphSelection(event.currentTarget);
    if (range && range.end > range.start) onClipboardText?.(value.slice(range.start, range.end));
  }

  function preserveContextSelection(event) {
    if (event.button !== 2 || event.target instanceof Element && event.target.closest("img.taoffice-word-picture")) return;
    const control = event.currentTarget;
    if (control.ownerDocument.activeElement !== control) return;
    const range = wordParagraphSelection(control);
    if (range && range.end > range.start) event.preventDefault();
  }

  return <div className="taoffice-word-line" data-heading={heading} data-word-style={styleId} data-word-rich={mixed || undefined}
    style={{ ...paragraphStyle, ...characterStyle }}>
    <div ref={setField} contentEditable role="textbox" spellCheck={false} aria-multiline="true" aria-label={name}
      data-testid="taoffice-word-paragraph" data-index={paragraph.id} data-word-paragraph={paragraph.index}
      data-word-style={styleId} data-location={paragraph.tableDepth ? "table" : "body"}
      onFocus={focus} onBlur={blur}
      onMouseDown={preserveContextSelection}
      onPointerDown={(event) => { event.currentTarget.dataset.pointerFocus = ""; }}
      onPointerUp={endPointerSelection} onPointerCancel={endPointerSelection}
      onKeyUp={selected} onInput={change} onKeyDown={key}
      onCopy={recordClipboardSelection} onCut={recordClipboardSelection} onPaste={paste}
      onDrop={(event) => event.preventDefault()}
      onCompositionStart={() => { composition.current = { value }; }}
      onCompositionEnd={commitComposition} />
  </div>;
}
