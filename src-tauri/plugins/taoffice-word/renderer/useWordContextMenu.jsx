import {
  indentKey, INDENT_STEP, MAX_PARAGRAPH_INDENT, paragraphFormatting,
} from "./wordFormatting.js";
import { wordParagraphPaste } from "./wordParagraphDom.js";
import {
  setWordParagraphSelection, WORD_PARAGRAPH_EDITOR, wordParagraphEditor, wordParagraphSelection,
} from "./wordParagraphSelection.js";
import { ordinaryWordParagraph } from "./wordParagraphStructure.js";
import { validWordText } from "./wordXml.js";
import {
  triggerPictureDownload, WordContextMenu, wordContextMenuAvailable,
} from "./WordContextMenu.jsx";

const { React } = globalThis.__taomniHost;

function paragraphLength(control) {
  return control.tagName === "TEXTAREA" ? control.value.length : control.textContent.length;
}

function paragraphDrawingSides(model, index) {
  const node = model?.nodes?.[index];
  const sides = new Map();
  if (!node) return sides;
  let drawingIndex = 0;
  for (const child of node.getElementsByTagName("*")) {
    if (child.namespaceURI === model.ns && (child.localName === "drawing" || child.localName === "pict")
      && child.parentElement?.localName === "r" && child.parentElement.parentElement === node) {
      sides.set(drawingIndex++, -1);
    }
  }
  return sides;
}

function keyboardAnchorPoint(field) {
  const selection = field.ownerDocument.getSelection?.();
  if (selection?.rangeCount && field.contains(selection.anchorNode)) {
    const rect = selection.getRangeAt(0).getBoundingClientRect();
    if (rect.width || rect.height || rect.left || rect.top) {
      return { x: rect.left, y: rect.bottom + 4 };
    }
  }
  const rect = field.getBoundingClientRect();
  return { x: rect.left + 12, y: rect.top + Math.min(24, Math.max(12, rect.height / 2)) };
}

export function useWordContextMenu({
  document, model, draft, surface, bullets, format, review, active = true,
  focusRequest, selectParagraph, onSelectRange, onStructure, setSelectedBox, setStructureNotice,
  label, platform,
}) {
  const [request, setRequest] = React.useState(null);
  const clipboardRef = React.useRef({ text: "", synced: false });
  const latestRef = React.useRef(null);
  latestRef.current = { document, model, draft, format, review, onStructure };

  React.useEffect(() => {
    setRequest(null);
  }, [active, document]);

  function recordClipboardText(text) {
    if (typeof text === "string" && text.length) {
      clipboardRef.current = { text, synced: true };
    }
  }

  function writeClipboard(text) {
    clipboardRef.current = { text, synced: false };
    const writer = globalThis.navigator?.clipboard?.writeText;
    if (typeof writer !== "function") return;
    void Promise.resolve(writer.call(globalThis.navigator.clipboard, text)).then(
      () => {
        if (clipboardRef.current?.text === text) clipboardRef.current.synced = true;
      },
      () => {},
    );
  }

  async function readClipboard() {
    const internal = clipboardRef.current;
    if (internal && !internal.synced && internal.text) return internal.text;
    const reader = globalThis.navigator?.clipboard?.readText;
    if (typeof reader === "function") {
      try {
        const text = await reader.call(globalThis.navigator.clipboard);
        if (text) return text;
      } catch { /* Fall back to the in-session clipboard when system read is unavailable. */ }
    }
    return internal?.text ?? "";
  }

  function restoreParagraph(index, start, end = start, direction = "forward") {
    if (index == null) return;
    const apply = () => {
      const control = wordParagraphEditor(surface.current, index);
      if (!control) return;
      const limit = paragraphLength(control);
      control.focus({ preventScroll: true });
      setWordParagraphSelection(control, Math.min(start, limit), Math.min(end, limit), direction);
    };
    apply();
    if (typeof requestAnimationFrame === "function") requestAnimationFrame(apply);
  }

  function resolveHit(target) {
    if (!(target instanceof Element)) return null;
    if (target.closest('[role="dialog"], .taoffice-word-textbox')) return null;
    const picture = target.closest("img.taoffice-word-picture");
    if (picture) {
      const field = picture.closest(WORD_PARAGRAPH_EDITOR);
      const index = field ? Number(field.dataset.wordParagraph) : null;
      const paragraph = index != null ? document.paragraphs.find((item) => item.index === index) ?? null : null;
      return {
        kind: "picture",
        field,
        paragraph,
        trigger: field ?? picture,
        picture: {
          src: picture.getAttribute("src") || picture.src,
          alt: picture.getAttribute("alt") || "",
          path: picture.dataset.wordPicturePath || "",
        },
      };
    }
    const field = target.closest(WORD_PARAGRAPH_EDITOR) ?? target.closest("td")?.querySelector(WORD_PARAGRAPH_EDITOR);
    if (!field) return null;
    const index = Number(field.dataset.wordParagraph);
    const paragraph = document.paragraphs.find((item) => item.index === index);
    if (!paragraph) return null;
    return {
      kind: field.dataset.location === "table" ? "table" : "body",
      field,
      paragraph,
      trigger: field,
      picture: null,
    };
  }

  function openMenu(target, point) {
    if (!wordContextMenuAvailable()) return false;
    const hit = resolveHit(target);
    if (!hit) return false;
    if (hit.field && hit.paragraph) {
      const { field, paragraph } = hit;
      const value = draft.edits.get(paragraph.id) ?? paragraph.text;
      let range = field.ownerDocument.activeElement === field ? wordParagraphSelection(field) : null;
      if (!range) {
        field.focus({ preventScroll: true });
        range = wordParagraphSelection(field) ?? { start: 0, end: 0, direction: "forward" };
      }
      setSelectedBox(null);
      selectParagraph(paragraph.index);
      const selectionPayload = {
        index: paragraph.index,
        revisions: paragraph.revisions,
        start: range.start,
        end: range.end,
        selectedText: value.slice(range.start, range.end),
        trackable: !paragraph.revisions && ordinaryWordParagraph(model, model.nodes[paragraph.index]),
      };
      onSelectRange(selectionPayload);
      setRequest({
        kind: hit.kind,
        point,
        trigger: hit.trigger,
        paragraph,
        range,
        selectionPayload,
        value,
        readOnly: !document.editable || Boolean(paragraph.revisions),
        isBullet: bullets.has(paragraph.index),
        picture: hit.picture,
      });
      return true;
    }
    setRequest({
      kind: "picture",
      point,
      trigger: hit.trigger,
      paragraph: null,
      range: null,
      selectionPayload: null,
      value: "",
      readOnly: true,
      isBullet: false,
      picture: hit.picture,
    });
    return true;
  }

  function onContextMenu(event) {
    if (openMenu(event.target, { x: event.clientX, y: event.clientY })) {
      event.preventDefault();
      event.stopPropagation();
    }
  }

  function onKeyDown(event) {
    if (event.defaultPrevented || event.nativeEvent.isComposing || event.keyCode === 229) return;
    const isMenuKey = event.key === "ContextMenu" || (event.shiftKey && event.key === "F10");
    if (!isMenuKey || event.ctrlKey || event.metaKey || event.altKey) return;
    const field = event.target instanceof Element ? event.target.closest(WORD_PARAGRAPH_EDITOR) : null;
    if (!field) return;
    if (openMenu(field, keyboardAnchorPoint(field))) {
      event.preventDefault();
      event.stopPropagation();
    }
  }

  const commands = React.useMemo(() => {
    if (!request) return null;
    const { paragraph, range, selectionPayload, value, readOnly } = request;
    const index = paragraph?.index;
    const start = range?.start ?? 0;
    const end = range?.end ?? 0;
    const direction = range?.direction ?? "forward";
    const pf = index != null ? paragraphFormatting(model, index) : null;
    const bullet = index != null ? bullets.get(index) : null;
    const indentStorageKey = index != null ? indentKey(index) : null;
    const currentIndent = index != null
      ? Number(draft.edits.get(indentStorageKey) ?? bullet?.indent ?? pf?.indent ?? 0)
      : 0;
    return {
      saving: draft.saving,
      alignment: index != null ? format?.paragraphAlignment(index) : undefined,
      canCaption: Boolean(paragraph && !readOnly && !draft.saving),
      canComment: Boolean(review?.canComment(selectionPayload)),
      canTrackChange: Boolean(review?.canTrackChange(selectionPayload)),
      markState(mark) {
        return selectionPayload ? format?.markState(mark, selectionPayload) ?? null : null;
      },
      copy() {
        if (!paragraph || !(end > start)) return;
        writeClipboard(value.slice(start, end));
        restoreParagraph(index, start, end, direction);
      },
      cut() {
        if (!paragraph || readOnly || draft.saving || !(end > start)) return;
        writeClipboard(value.slice(start, end));
        const next = value.slice(0, start) + value.slice(end);
        setStructureNotice("");
        draft.edit(paragraph.id, next, paragraph.text);
        restoreParagraph(index, start, start);
      },
      paste() {
        if (!paragraph || readOnly || draft.saving) return;
        const targetDocument = document;
        void readClipboard().then((input) => {
          const current = latestRef.current;
          if (!input || current.document !== targetDocument || current.draft.saving) {
            restoreParagraph(index, start, end, direction);
            return;
          }
          const liveValue = current.draft.edits.get(paragraph.id) ?? paragraph.text;
          const clamped = {
            start: Math.min(start, liveValue.length),
            end: Math.min(end, liveValue.length),
          };
          const { next, caret } = wordParagraphPaste(liveValue, clamped, input);
          if (validWordText(next) && next !== liveValue) {
            setStructureNotice("");
            current.draft.edit(paragraph.id, next, paragraph.text);
            restoreParagraph(index, caret, caret);
            return;
          }
          restoreParagraph(index, clamped.start, clamped.end, direction);
        });
      },
      selectAll() {
        if (!paragraph || !value.length) return;
        onSelectRange({
          ...selectionPayload,
          start: 0,
          end: value.length,
          selectedText: value,
        });
        restoreParagraph(index, 0, value.length, "forward");
      },
      toggleMark(mark) {
        if (!paragraph || !selectionPayload || draft.saving) return;
        if (format?.toggle(mark, selectionPayload)) {
          restoreParagraph(index, start, end, direction);
        }
      },
      align(nextAlignment) {
        if (!paragraph || readOnly || draft.saving || !format) return;
        format.align(nextAlignment, index);
        restoreParagraph(index, start, end, direction);
      },
      indent: {
        canIncrease: Boolean(paragraph && !readOnly && !draft.saving && currentIndent < MAX_PARAGRAPH_INDENT),
        canDecrease: Boolean(paragraph && !readOnly && !draft.saving && currentIndent > 0),
        increase() {
          if (!paragraph || readOnly || draft.saving) return;
          const nextIndent = Math.min(MAX_PARAGRAPH_INDENT, currentIndent + INDENT_STEP);
          draft.edit(indentStorageKey, String(nextIndent), String(pf.indent));
          restoreParagraph(index, start, end, direction);
        },
        decrease() {
          if (!paragraph || readOnly || draft.saving) return;
          const nextIndent = Math.max(0, currentIndent - INDENT_STEP);
          draft.edit(indentStorageKey, String(nextIndent), String(pf.indent));
          restoreParagraph(index, start, end, direction);
        },
      },
      insertCaption() {
        if (!paragraph || readOnly || draft.saving) return;
        try {
          const pictureSides = paragraphDrawingSides(model, index);
          const focus = onStructure({
            kind: "split",
            index,
            start: value.length,
            end: value.length,
            pictureSides,
          });
          if (!focus) {
            setStructureNotice(label("此段落无法拆分。", "This paragraph cannot be split."));
            restoreParagraph(index, value.length, value.length);
            return;
          }
          focusRequest.current = focus;
          setStructureNotice("");
        } catch (failure) {
          setStructureNotice(failure?.message ?? String(failure));
        }
      },
      savePicture() {
        triggerPictureDownload(request.picture, surface.current?.ownerDocument);
        if (paragraph) restoreParagraph(index, start, end, direction);
      },
      openComment() {
        if (!selectionPayload) return;
        review?.openComment(selectionPayload, request.trigger);
      },
      openTrackChange() {
        if (!selectionPayload) return;
        review?.openTrackChange(selectionPayload, request.trigger);
      },
      restoreFocus() {
        if (paragraph) restoreParagraph(index, start, end, direction);
      },
    };
  }, [request, document, model, draft, bullets, format, review, onSelectRange, onStructure, focusRequest, surface, setStructureNotice, label]);

  const menu = request && commands
    ? <WordContextMenu request={request} close={() => setRequest(null)} commands={commands} label={label} platform={platform} />
    : null;

  return { menu, onContextMenu, onKeyDown, recordClipboardText };
}
