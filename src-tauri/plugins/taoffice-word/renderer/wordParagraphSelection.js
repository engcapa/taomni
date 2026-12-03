export const WORD_PARAGRAPH_EDITOR = "[data-word-paragraph]";

export function wordParagraphEditor(surface, index) {
  return surface?.querySelector(`[data-word-paragraph="${index}"]`);
}

export function wordParagraphSelection(editor) {
  if (editor.tagName === "TEXTAREA") {
    return { start: editor.selectionStart, end: editor.selectionEnd, direction: editor.selectionDirection };
  }
  const selection = editor.ownerDocument.getSelection();
  if (!selection?.rangeCount || !editor.contains(selection.anchorNode) || !editor.contains(selection.focusNode)) return null;
  const range = selection.getRangeAt(0);
  const before = editor.ownerDocument.createRange();
  before.selectNodeContents(editor);
  before.setEnd(range.startContainer, range.startOffset);
  const start = before.toString().length;
  return { start, end: start + range.toString().length,
    direction: selection.anchorNode === range.startContainer && selection.anchorOffset === range.startOffset ? "forward" : "backward" };
}

export function wordSelectedPictureSides(editor) {
  const selection = editor.ownerDocument.getSelection();
  if (!selection?.rangeCount) return undefined;
  const range = selection.getRangeAt(0);
  const sides = new Map();
  for (const img of editor.querySelectorAll("img[data-word-object]")) {
    const index = Number(img.dataset.wordObject);
    const side = range.comparePoint(img, 0);
    // A grouped drawing is indivisible. A partial selection keeps it intact.
    if (!sides.has(index) || sides.get(index) === side) sides.set(index, side);
    else sides.set(index, 1);
  }
  return sides;
}

function textPoint(editor, offset) {
  const walker = editor.ownerDocument.createTreeWalker(editor, editor.ownerDocument.defaultView.NodeFilter.SHOW_TEXT);
  let last;
  while (walker.nextNode()) {
    const text = walker.currentNode;
    if (offset <= text.length) return [text, offset];
    offset -= text.length;
    last = text;
  }
  return last ? [last, last.length] : [editor, 0];
}

export function setWordParagraphSelection(editor, start, end = start, direction = "forward") {
  if (editor.tagName === "TEXTAREA") {
    editor.setSelectionRange(start, end, direction);
    return;
  }
  const anchor = textPoint(editor, direction === "backward" ? end : start);
  const focus = textPoint(editor, direction === "backward" ? start : end);
  editor.ownerDocument.getSelection()?.setBaseAndExtent(...anchor, ...focus);
}
