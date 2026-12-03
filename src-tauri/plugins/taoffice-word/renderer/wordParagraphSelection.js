export const WORD_PARAGRAPH_EDITOR = "[data-word-paragraph]";

function paragraphField(node) {
  const element = node?.nodeType === 1 ? node : node?.parentElement;
  return element?.closest?.(WORD_PARAGRAPH_EDITOR) ?? null;
}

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

function localOffset(field, node, offset) {
  const range = field.ownerDocument.createRange();
  range.selectNodeContents(field);
  range.setEnd(node, offset);
  return range.toString().length;
}

export function wordDocumentSelection(surface) {
  const selection = surface?.ownerDocument.getSelection();
  if (!selection?.rangeCount || selection.isCollapsed) return null;
  const range = selection.getRangeAt(0);
  const first = paragraphField(range.startContainer);
  const last = paragraphField(range.endContainer);
  if (!first || !last || first === last || !surface.contains(first) || !surface.contains(last)) return null;
  const start = localOffset(first, range.startContainer, range.startOffset);
  const end = localOffset(last, range.endContainer, range.endOffset);
  return { index: Number(first.dataset.wordParagraph), endIndex: Number(last.dataset.wordParagraph), start, end };
}

// WebKit clamps Selection.modify and setBaseAndExtent to one editing host.
// Share the host only while moving the selection. Text and IME events then
// continue to belong to the focused paragraph.
export function moveWordSelection(surface, move) {
  const selection = surface.ownerDocument.getSelection();
  const anchor = [selection.anchorNode, selection.anchorOffset];
  const focus = [selection.focusNode, selection.focusOffset];
  surface.contentEditable = "true";
  try {
    move(selection);
    if (![selection.anchorNode, selection.focusNode].every(node => {
      const field = paragraphField(node);
      return field?.getAttribute("contenteditable") === "true" && surface.contains(field);
    })) selection.setBaseAndExtent(...anchor, ...focus);
  } finally {
    surface.removeAttribute("contenteditable");
  }
  const field = paragraphField(selection.anchorNode);
  if (field && field === paragraphField(selection.focusNode) && field !== surface.ownerDocument.activeElement) {
    const endpoints = [selection.anchorNode, selection.anchorOffset, selection.focusNode, selection.focusOffset];
    field.focus({ preventScroll: true });
    selection.setBaseAndExtent(...endpoints);
  }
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

export function wordParagraphPoint(editor, offset) {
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
  const anchor = wordParagraphPoint(editor, direction === "backward" ? end : start);
  const focus = wordParagraphPoint(editor, direction === "backward" ? start : end);
  editor.ownerDocument.getSelection()?.setBaseAndExtent(...anchor, ...focus);
}
