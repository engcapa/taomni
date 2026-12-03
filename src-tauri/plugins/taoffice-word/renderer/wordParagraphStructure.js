import { wordFormatting } from "./wordFormatting.js";
import { editableParagraphs, MAX_PARAGRAPH_LENGTH, validWordTextBoundary } from "./wordXml.js";

const STRUCTURAL_PROPERTIES = new Set(["sectPr", "pPrChange", "numPr", "pageBreakBefore", "framePr"]);

export function ordinaryWordParagraph(model, node) {
  return node?.parentElement === model.body && plainRuns(model, node, false);
}

function plainRuns(model, node, allowList) {
  if (!node || node.localName !== "p" || node.namespaceURI !== model.ns) return false;
  if (Array.from(node.children).some((child) => child.namespaceURI !== model.ns || !["pPr", "r"].includes(child.localName) && !(allowList && child.localName === "proofErr"))) return false;
  const props = model.child(node, "pPr");
  return !model.children(props).some((child) => STRUCTURAL_PROPERTIES.has(child.localName) && !(allowList && child.localName === "numPr"))
    && node.getElementsByTagNameNS(model.ns, "rPrChange").length === 0
    && node.getElementsByTagNameNS(model.ns, "commentReference").length === 0;
}

export function changeWordParagraph(xml, { kind, index, start, end }) {
  const model = wordFormatting(xml);
  const node = model.nodes[index];
  const parent = node?.parentElement;
  const sameStory = parent === model.body || parent?.namespaceURI === model.ns && parent.localName === "tc";
  if (!sameStory || !plainRuns(model, node, kind === "split")) return null;
  const editable = editableParagraphs(xml);
  const paragraph = editable.find((item) => item.index === index);
  if (!paragraph) return null;
  if (kind === "split") return splitParagraph(xml, model, node, paragraph, start, end);
  if (kind === "merge") {
    const before = node.previousElementSibling;
    if (!plainRuns(model, before, false)) return null;
    const previous = editable.find((item) => model.nodes[item.index] === before);
    if (!previous || previous.text.length + paragraph.text.length > MAX_PARAGRAPH_LENGTH) return null;
    return joinParagraphs(xml, model, before, node, previous, paragraph);
  }
  return null;
}

function runs(model, node) {
  return model.children(node).filter((child) => child.localName === "r");
}

function runText(model, node) {
  return model.children(node).filter((child) => child.localName === "t");
}

function setText(slot, value) {
  slot.textContent = value;
  if (value.trim() !== value) slot.setAttributeNS("http://www.w3.org/XML/1998/namespace", "xml:space", "preserve");
}

function appendFragment(model, target, run, values) {
  if (!values.some(Boolean)) return;
  const copy = run.cloneNode(true);
  runText(model, copy).forEach((slot, index) => {
    if (values[index]) setText(slot, values[index]);
    else slot.remove();
  });
  target.append(copy);
}

function addEmptyRun(model, paragraph, styleRun) {
  if (runs(model, paragraph).length) return;
  const run = styleRun.cloneNode(false);
  const props = model.child(styleRun, "rPr");
  if (props) run.append(props.cloneNode(true));
  const template = runText(model, styleRun)[0];
  const text = template?.cloneNode(false) ?? run.ownerDocument.createElementNS(model.ns, model.root.prefix ? model.root.prefix + ":t" : "t");
  run.append(text);
  paragraph.append(run);
}

function splitParagraph(xml, model, node, paragraph, start, end) {
  if (!validWordTextBoundary(paragraph.text, start) || !validWordTextBoundary(paragraph.text, end) || end < start) return null;
  const numbering = model.child(model.child(node, "pPr"), "numPr");
  const listId = model.child(numbering, "numId");
  if (!paragraph.text && listId && model.attr(listId, "val") !== "0") {
    // An empty item ends this list without modifying surrounding paragraphs.
    listId.setAttributeNS(model.ns, listId.getAttributeNodeNS(model.ns, "val")?.name ?? "w:val", "0");
    const replacement = new XMLSerializer().serializeToString(node);
    return { xml: xml.slice(0, paragraph.start) + replacement + xml.slice(paragraph.end),
      focus: { index: paragraph.index, caret: 0 } };
  }
  const before = node.cloneNode(false);
  const after = node.ownerDocument.createElementNS(model.ns, node.nodeName);
  const props = model.child(node, "pPr");
  if (props) {
    before.append(props.cloneNode(true));
    after.append(props.cloneNode(true));
  }
  const sourceRuns = runs(model, node);
  let offset = 0;
  let boundaryRun = sourceRuns[0];
  for (const run of sourceRuns) {
    const left = [];
    const right = [];
    for (const slot of runText(model, run)) {
      const value = slot.textContent;
      left.push(value.slice(0, Math.max(0, start - offset)));
      right.push(value.slice(Math.max(0, end - offset)));
      if (offset <= end) boundaryRun = run;
      offset += value.length;
    }
    appendFragment(model, before, run, left);
    appendFragment(model, after, run, right);
  }
  addEmptyRun(model, before, boundaryRun);
  addEmptyRun(model, after, boundaryRun);
  const serializer = new XMLSerializer();
  const replacement = serializer.serializeToString(before) + serializer.serializeToString(after);
  return {
    xml: xml.slice(0, paragraph.start) + replacement + xml.slice(paragraph.end),
    focus: { index: paragraph.index + 1, caret: 0 },
  };
}

function joinParagraphs(xml, model, before, node, previous, paragraph) {
  const combined = before.cloneNode(true);
  for (const run of runs(model, node)) combined.append(run.cloneNode(true));
  return {
    xml: xml.slice(0, previous.start) + new XMLSerializer().serializeToString(combined) + xml.slice(paragraph.end),
    focus: { index: previous.index, caret: previous.text.length },
  };
}
