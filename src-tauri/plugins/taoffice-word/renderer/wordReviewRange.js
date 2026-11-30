const XML_NS = "http://www.w3.org/XML/1998/namespace";

export function wordReviewElement(model, document, name) {
  return document.createElementNS(model.ns, `${model.root.prefix || "w"}:${name}`);
}

export function setWordReviewAttribute(model, node, name, value) {
  node.setAttributeNS(model.ns, `${model.root.prefix || "w"}:${name}`, String(value));
}

export function wordRunText(model, run) {
  return model.children(run).filter((child) => child.localName === "t");
}

export function writeWordReviewText(node, text) {
  node.textContent = text;
  if (text.trim() !== text) node.setAttributeNS(XML_NS, "xml:space", "preserve");
}

export function wordRunLength(model, run) {
  return wordRunText(model, run).reduce((sum, slot) => sum + slot.textContent.length, 0);
}

function splitRun(model, run, offset) {
  const following = run.cloneNode(true);
  const right = wordRunText(model, following);
  wordRunText(model, run).forEach((slot, index) => {
    const value = slot.textContent;
    const start = value.slice(0, Math.max(0, offset));
    const end = value.slice(Math.max(0, offset));
    if (start) writeWordReviewText(slot, start);
    else slot.remove();
    if (end) writeWordReviewText(right[index], end);
    else right[index].remove();
    offset -= value.length;
  });
  run.after(following);
  return following;
}

/** Return the next node at an exact UTF-16 text boundary, splitting a formatted run when necessary. */
export function wordRangeBoundary(model, paragraph, offset, edge) {
  let cursor = 0;
  for (const run of model.children(paragraph).filter((node) => node.localName === "r")) {
    const size = wordRunLength(model, run);
    if (!size) continue;
    if (edge === "start" && offset === cursor) return run;
    if (offset > cursor && offset < cursor + size) return splitRun(model, run, offset - cursor);
    cursor += size;
    if (edge === "end" && offset === cursor) return run.nextSibling;
  }
  if (cursor === 0 && offset === 0) return null;
  throw new Error("Select a supported Word text range.");
}
