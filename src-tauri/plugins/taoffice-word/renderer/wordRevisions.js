import { wordFormatting } from "./wordFormatting.js";
import { ordinaryWordParagraph } from "./wordParagraphStructure.js";
import { setWordReviewAttribute, wordRangeBoundary, wordReviewElement, wordRunText, writeWordReviewText } from "./wordReviewRange.js";
import { editableParagraphs, validWordText, validWordTextBoundary } from "./wordXml.js";

const KINDS = new Set(["ins", "del"]);
const serializer = new XMLSerializer();

function paragraphUpdate(xml, paragraph, node) {
  return xml.slice(0, paragraph.start) + serializer.serializeToString(node) + xml.slice(paragraph.end);
}

function nextRevisionId(model) {
  const used = new Set();
  for (const node of model.root.getElementsByTagNameNS(model.ns, "*")) {
    const id = model.attr(node, "id");
    if (id !== null) used.add(id);
  }
  let number = 0;
  return () => {
    while (used.has(String(number))) number++;
    return String(number++);
  };
}

function trackedNode(model, node, kind, id, author, date) {
  const change = wordReviewElement(model, node.ownerDocument, kind);
  for (const [name, value] of Object.entries({ id, author, date })) setWordReviewAttribute(model, change, name, value);
  return change;
}

function convertSlots(model, run, name, next) {
  for (const slot of model.children(run).filter((child) => child.localName === name)) {
    const replacement = wordReviewElement(model, run.ownerDocument, next);
    for (const attribute of slot.attributes) {
      if (attribute.namespaceURI === "http://www.w3.org/2000/xmlns/") continue;
      replacement.setAttributeNS(attribute.namespaceURI, attribute.name, attribute.value);
    }
    writeWordReviewText(replacement, slot.textContent);
    slot.replaceWith(replacement);
  }
}

function selectedRuns(node, first, after) {
  const runs = [];
  for (let child = first; child && child !== after && child.parentNode === node; child = child.nextSibling) {
    if (child.nodeType === 1) runs.push(child);
  }
  return runs;
}

function insertRun(model, node, template, text) {
  const run = wordReviewElement(model, node.ownerDocument, "r");
  const properties = model.child(template, "rPr");
  if (properties) run.append(properties.cloneNode(true));
  const slot = wordReviewElement(model, node.ownerDocument, "t");
  writeWordReviewText(slot, text);
  run.append(slot);
  return run;
}

export function trackWordRevision(xml, { index, start, end, selectedText, text, author, date }) {
  const paragraph = editableParagraphs(xml).find((entry) => entry.index === index);
  if (!paragraph || paragraph.revisions || !validWordText(text)
      || !validWordTextBoundary(paragraph.text, start) || !validWordTextBoundary(paragraph.text, end)
      || end < start || paragraph.text.slice(start, end) !== selectedText || selectedText === text
      || !validWordText(paragraph.text.slice(0, start) + text + paragraph.text.slice(end))) return null;
  const model = wordFormatting(xml);
  const node = model.nodes[index];
  if (!ordinaryWordParagraph(model, node)) return null;

  const after = wordRangeBoundary(model, node, end, end === start && end !== paragraph.text.length ? "start" : "end");
  const first = end > start ? wordRangeBoundary(model, node, start, "start") : after;
  const runs = end > start ? selectedRuns(node, first, after) : [];
  const before = first?.previousElementSibling ?? node.lastElementChild;
  const template = first?.localName === "r" ? first : before?.localName === "r" ? before : null;
  const allocate = nextRevisionId(model);
  let id;
  if (runs.length) {
    id = allocate();
    const deletion = trackedNode(model, node, "del", id, author, date);
    node.insertBefore(deletion, first);
    for (const run of runs) {
      convertSlots(model, run, "t", "delText");
      deletion.append(run);
    }
  }
  if (text) {
    id = allocate();
    const insertion = trackedNode(model, node, "ins", id, author, date);
    insertion.append(insertRun(model, node, template, text));
    node.insertBefore(insertion, after);
  }
  return { xml: paragraphUpdate(xml, paragraph, node), id };
}

function reviewableRuns(model, node) {
  const runs = Array.from(node.children);
  const name = node.localName === "ins" ? "t" : "delText";
  return runs.length && runs.every((run) => run.namespaceURI === model.ns && run.localName === "r"
    && Array.from(run.children).every((child) => child.namespaceURI === model.ns && (child.localName === "rPr" || child.localName === name)));
}

export function readWordRevisions(xml) {
  const model = wordFormatting(xml);
  const paragraphs = new Set(editableParagraphs(xml).filter((paragraph) => paragraph.revisions).map((paragraph) => paragraph.index));
  return model.nodes.flatMap((paragraph, index) => model.children(paragraph).flatMap((node) => {
    if (!KINDS.has(node.localName)) return [];
    const kind = node.localName;
    const id = model.attr(node, "id");
    const author = model.attr(node, "author");
    const name = kind === "ins" ? "t" : "delText";
    const text = Array.from(node.getElementsByTagNameNS(model.ns, name)).map((slot) => slot.textContent).join("");
    return [{ index, id, kind, author, text, available: id !== null && paragraphs.has(index) && Boolean(reviewableRuns(model, node)) }];
  }));
}

export function resolveWordRevision(xml, { index, id, kind, accept }) {
  if (!KINDS.has(kind) || typeof accept !== "boolean") return null;
  const paragraph = editableParagraphs(xml).find((entry) => entry.index === index && entry.revisions);
  if (!paragraph) return null;
  const model = wordFormatting(xml);
  const node = model.nodes[index];
  const matches = model.children(node).filter((child) => child.localName === kind && model.attr(child, "id") === id);
  if (id === null || matches.length !== 1 || !reviewableRuns(model, matches[0])) return null;
  const wrapper = matches[0];
  const keep = kind === "ins" ? accept : !accept;
  if (keep) {
    const runs = model.children(wrapper);
    if (kind === "del") for (const run of runs) convertSlots(model, run, "delText", "t");
    wrapper.replaceWith(...runs);
  } else {
    wrapper.remove();
    const needsRun = !model.children(node).some((child) => KINDS.has(child.localName)
      || child.localName === "r" && wordRunText(model, child).length);
    if (needsRun) node.append(insertRun(model, node, null, ""));
  }
  return { xml: paragraphUpdate(xml, paragraph, node) };
}
