export function slideTextSelection(field) {
  const owner = field.ownerDocument;
  const selection = owner.getSelection();
  if (!selection?.rangeCount || !field.contains(selection.anchorNode) || !field.contains(selection.focusNode)) return null;
  const range = selection.getRangeAt(0);
  const prefix = owner.createRange();
  prefix.selectNodeContents(field);
  prefix.setEnd(range.startContainer, range.startOffset);
  const start = prefix.toString().length;
  return {
    start, end: start + range.toString().length,
    backward: selection.anchorNode !== range.startContainer || selection.anchorOffset !== range.startOffset,
  };
}

export function restoreSlideTextSelection(field, { start, end, backward }) {
  const owner = field.ownerDocument;
  function point(offset) {
    const walker = owner.createTreeWalker(field, owner.defaultView.NodeFilter.SHOW_TEXT);
    let last;
    while (walker.nextNode()) {
      const text = walker.currentNode;
      if (offset <= text.length) return [text, offset];
      offset -= text.length;
      last = text;
    }
    return last ? [last, last.length] : [field, 0];
  }
  owner.getSelection()?.setBaseAndExtent(...point(backward ? end : start), ...point(backward ? start : end));
}
