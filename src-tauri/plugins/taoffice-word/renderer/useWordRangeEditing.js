import { moveWordSelection, wordDocumentSelection } from "./wordParagraphSelection.js";

const { React } = globalThis.__taomniHost;
const fieldSelector = '[data-word-paragraph][contenteditable="true"]';
const arrowMovement = {
  ArrowLeft: ["left", "character"], ArrowRight: ["right", "character"],
  ArrowUp: ["backward", "line"], ArrowDown: ["forward", "line"],
};

function stop(event) {
  event.preventDefault();
  event.stopPropagation();
}

function pointerPoint(owner, event) {
  const caret = owner.caretPositionFromPoint?.(event.clientX, event.clientY);
  if (caret) return [caret.offsetNode, caret.offset];
  const range = owner.caretRangeFromPoint?.(event.clientX, event.clientY);
  return range && [range.startContainer, range.startOffset];
}

export function useWordRangeEditing({ surface, active, docx, onStructure, focusRequest, setNotice, onSelectRange, label }) {
  const drag = React.useRef(null);
  const composition = React.useRef(null);
  const latest = React.useRef(null);
  const selection = () => active && wordDocumentSelection(surface.current);

  function replace(range, text) {
    try {
      const focus = onStructure({ kind: "replaceRange", ...range, text: text.replace(/[\r\n\t]+/gu, " ") });
      if (focus) {
        focusRequest.current = focus;
        setNotice("");
        return true;
      }
      setNotice(label("此选区无法合并为一个可编辑段落。", "This selection cannot be merged into one editable paragraph."));
    } catch (failure) {
      setNotice(failure?.message ?? String(failure));
    }
    return false;
  }

  function key(event) {
    if (!active || event.defaultPrevented || (event.target !== surface.current && !event.target.closest?.(fieldSelector))) return;
    if (event.nativeEvent.isComposing || event.keyCode === 229 || event.key === "Dead") {
      const range = selection();
      if (range && !composition.current) {
        composition.current = { range, docx };
        const caret = surface.current.ownerDocument.getSelection();
        const field = surface.current.querySelector('[data-word-paragraph="' + range.index + '"]');
        const point = caret.getRangeAt(0).cloneRange();
        field.focus({ preventScroll: true });
        caret.collapse(point.startContainer, point.startOffset);
      }
      return;
    }
    const native = surface.current.ownerDocument.getSelection();
    const movement = arrowMovement[event.key];
    const modifier = event.ctrlKey || event.metaKey || event.altKey;
    if (event.shiftKey && !modifier && movement && native?.rangeCount && native.modify) {
      stop(event);
      moveWordSelection(surface.current, current => current.modify("extend", ...movement));
      if (selection()) onSelectRange(null);
      return;
    }
    const range = selection();
    if (!range) return;
    if (event.key === "Backspace" || event.key === "Delete") {
      stop(event);
      replace(range, "");
    } else if (!modifier && event.key.length === 1) {
      stop(event);
      replace(range, event.key);
    } else if (event.key === "Enter") {
      stop(event);
      setNotice(label("请先将插入点移到要拆分的段落。", "Place the caret in the paragraph to split."));
    } else if (!modifier && !event.shiftKey && movement) {
      const boundary = native.getRangeAt(0).cloneRange();
      boundary.collapse(["ArrowLeft", "ArrowUp"].includes(event.key));
      const node = boundary.startContainer;
      const element = node.nodeType === 1 ? node : node.parentElement;
      stop(event);
      element.closest(fieldSelector)?.focus();
      native.collapse(node, boundary.startOffset);
    }
  }

  function clipboard(event) {
    const range = selection();
    if (!range || !event.clipboardData) return;
    stop(event);
    if (event.type === "paste") {
      const text = event.clipboardData.getData("text/plain");
      if (text) replace(range, text);
      return;
    }
    const text = surface.current.ownerDocument.getSelection().toString();
    if (event.type === "copy" || replace(range, "")) event.clipboardData.setData("text/plain", text);
  }

  function mouseDown(event) {
    drag.current = null;
    composition.current = null;
    if (event.button !== 0 || !event.target.closest(fieldSelector)) return;
    const owner = surface.current.ownerDocument;
    const native = owner.getSelection();
    if (event.shiftKey && surface.current.contains(native.anchorNode)) {
      const end = pointerPoint(owner, event);
      if (!end) return;
      stop(event);
      moveWordSelection(surface.current, current => current.setBaseAndExtent(current.anchorNode, current.anchorOffset, ...end));
      if (selection()) onSelectRange(null);
    } else {
      drag.current = pointerPoint(owner, event);
    }
  }

  function mouseMove(event) {
    const start = drag.current;
    if (!start || event.buttons !== 1 || !start[0].isConnected) return;
    const field = event.target.closest(fieldSelector);
    if (!field || field.contains(start[0]) && !selection()) return;
    const end = pointerPoint(surface.current.ownerDocument, event);
    if (!end) return;
    stop(event);
    moveWordSelection(surface.current, current => current.setBaseAndExtent(...start, ...end));
    if (selection()) onSelectRange(null);
  }

  // beforeinput also receives text committed by accessibility tools or a virtual keyboard.
  latest.current = event => {
    const range = selection();
    if (!range || event.isComposing || !event.cancelable) return;
    stop(event);
    if (event.inputType === "insertText" || event.inputType === "insertReplacementText") replace(range, event.data ?? "");
    else if (event.inputType.startsWith("delete")) replace(range, "");
  };
  React.useEffect(() => {
    const node = surface.current;
    const beforeInput = event => latest.current(event);
    node.addEventListener("beforeinput", beforeInput, true);
    return () => node.removeEventListener("beforeinput", beforeInput, true);
  }, [surface]);

  return {
    handlers: { onKeyDownCapture: key, onCopyCapture: clipboard, onCutCapture: clipboard, onPasteCapture: clipboard,
      onMouseDownCapture: mouseDown, onMouseMoveCapture: mouseMove, onMouseUpCapture: () => { drag.current = null; },
      onCompositionStartCapture: () => {
        const range = selection();
        if (range) composition.current = { range, docx };
        if (!range) return;
        const native = surface.current.ownerDocument.getSelection();
        native.collapse(native.anchorNode, native.anchorOffset);
      } },
    finishComposition(text) {
      const pending = composition.current;
      composition.current = null;
      if (!pending) return false;
      if (pending.docx === docx && text) replace(pending.range, text);
      return true;
    },
  };
}
