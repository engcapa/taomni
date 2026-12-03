import { wordFormatting } from "./wordFormatting.js";
import { editableParagraphs, MAX_PARAGRAPH_LENGTH, validWordText, validWordTextBoundary } from "./wordXml.js";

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

export function changeWordParagraph(xml, operation) {
  const { kind, index } = operation;
  const model = wordFormatting(xml);
  const node = model.nodes[index];
  const parent = node?.parentElement;
  const sameStory = parent === model.body || parent?.namespaceURI === model.ns && parent.localName === "tc";
  if (!sameStory || !plainRuns(model, node, kind === "split")) return null;
  const editable = editableParagraphs(xml);
  const paragraph = editable.find((item) => item.index === index);
  if (!paragraph) return null;
  if (kind === "replaceRange") return replaceRange(xml, model, editable, paragraph, operation);
  if (kind === "split") return splitParagraph(xml, model, node, paragraph, operation);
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

function appendRun(model, target, source, contents) {
  if (!contents.length) return;
  const run = source.cloneNode(false);
  const props = model.child(source, "rPr");
  if (props) run.append(props.cloneNode(true));
  run.append(...contents);
  target.append(run);
}

function appendText(contents, slot, value) {
  if (!value) return;
  const copy = slot.cloneNode(false);
  setText(copy, value);
  contents.push(copy);
}

function addEmptyRun(model, paragraph, styleRun) {
  // An empty w:p without runs is a valid, editable Word paragraph.
  if (!styleRun || runs(model, paragraph).length) return;
  const run = styleRun.cloneNode(false);
  const props = model.child(styleRun, "rPr");
  if (props) run.append(props.cloneNode(true));
  const template = runText(model, styleRun)[0];
  const text = template?.cloneNode(false) ?? run.ownerDocument.createElementNS(model.ns, model.root.prefix ? model.root.prefix + ":t" : "t");
  run.append(text);
  paragraph.append(run);
}

function splitParagraph(xml, model, node, paragraph, { start, end, pictureSides }) {
  if (!validWordTextBoundary(paragraph.text, start) || !validWordTextBoundary(paragraph.text, end) || end < start) return null;
  const numbering = model.child(model.child(node, "pPr"), "numPr");
  const listId = model.child(numbering, "numId");
  if (!paragraph.text && !node.getElementsByTagNameNS(model.ns, "drawing").length
    && !node.getElementsByTagNameNS(model.ns, "pict").length && listId && model.attr(listId, "val") !== "0") {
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
  let pictureIndex = 0;
  for (const run of sourceRuns) {
    const left = [];
    const right = [];
    for (const slot of run.children) {
      if (slot.namespaceURI !== model.ns) return null;
      if (slot.localName === "rPr") continue;
      if (slot.localName === "drawing" || slot.localName === "pict") {
        // Adjacent images have identical text offsets. Use their positions in
        // the actual selection. Keep unrendered package objects on one side.
        const side = pictureSides?.get(pictureIndex) ?? (offset < start ? -1 : 1);
        pictureIndex++;
        if (side !== 0) (side < 0 ? left : right).push(slot.cloneNode(true));
        continue;
      }
      if (slot.localName !== "t") return null;
      const value = slot.textContent;
      appendText(left, slot, value.slice(0, Math.max(0, start - offset)));
      appendText(right, slot, value.slice(Math.max(0, end - offset)));
      if (offset <= end) boundaryRun = run;
      offset += value.length;
    }
    appendRun(model, before, run, left);
    appendRun(model, after, run, right);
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

// Keep paragraph identity and paragraph properties at the start of the selection.
// The surviving run fragments keep their own character properties.
function replaceRange(xml, model, editable, first, { endIndex, start, end, text }) {
  const last = editable.find((item) => item.index === endIndex);
  if (!last || first.index >= endIndex || !validWordTextBoundary(first.text, start)
    || !validWordTextBoundary(last.text, end) || !validWordText(text)
    || !validWordText(first.text.slice(0, start) + text + last.text.slice(end))) return null;
  const firstNode = model.nodes[first.index];
  const lastNode = model.nodes[endIndex];
  let current = firstNode;
  for (;;) {
    if (!plainRuns(model, current, false) || runs(model, current).some(run =>
      Array.from(run.children).some(item => item.namespaceURI !== model.ns || !["rPr", "t"].includes(item.localName)))) return null;
    if (current === lastNode) break;
    current = current.nextElementSibling;
  }

  const merged = firstNode.cloneNode(false);
  const properties = model.child(firstNode, "pPr");
  if (properties) merged.append(properties.cloneNode(true));
  let remaining = start;
  let insert = text;
  for (const run of runs(model, firstNode)) {
    const contents = [];
    for (const slot of runText(model, run)) {
      const value = slot.textContent;
      let prefix = value.slice(0, remaining);
      if (remaining <= value.length) {
        prefix += insert;
        insert = "";
      }
      appendText(contents, slot, prefix);
      remaining = Math.max(0, remaining - value.length);
    }
    appendRun(model, merged, run, contents);
  }
  if (insert) {
    const qualified = name => firstNode.prefix ? firstNode.prefix + ":" + name : name;
    const slot = firstNode.ownerDocument.createElementNS(model.ns, qualified("t"));
    const run = runs(model, firstNode)[0] ?? firstNode.ownerDocument.createElementNS(model.ns, qualified("r"));
    setText(slot, insert);
    appendRun(model, merged, run, [slot]);
  }
  remaining = end;
  for (const run of runs(model, lastNode)) {
    const contents = [];
    for (const slot of runText(model, run)) {
      appendText(contents, slot, slot.textContent.slice(remaining));
      remaining = Math.max(0, remaining - slot.textContent.length);
    }
    appendRun(model, merged, run, contents);
  }
  addEmptyRun(model, merged, runs(model, firstNode)[0]);
  return { xml: xml.slice(0, first.start) + new XMLSerializer().serializeToString(merged) + xml.slice(last.end),
    focus: { index: first.index, caret: start + text.length } };
}
