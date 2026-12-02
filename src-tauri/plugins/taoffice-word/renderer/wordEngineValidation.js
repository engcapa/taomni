import { wordFormatting } from "./wordFormatting.js";
import { wordRunText } from "./wordReviewRange.js";
import { editableParagraphs } from "./wordXml.js";

const XMLNS = "http://www.w3.org/2000/xmlns/";
const SIMPLE_TEXT = /^[\p{Script=Latin}\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Hangul}\p{Script=Common}\p{Script=Inherited}]*$/u;

function attributes(node) {
  return Array.from(node.attributes).filter(({ namespaceURI }) => namespaceURI !== XMLNS)
    .map(({ namespaceURI, localName, value }) => [namespaceURI, localName, value]).sort();
}

function elementShape(node) {
  if (!node) return null;
  return [node.namespaceURI, node.localName, attributes(node), Array.from(node.childNodes).flatMap((child) => {
    if (child.nodeType === 1) return [elementShape(child)];
    return child.nodeType === 3 && child.textContent.trim() ? [child.textContent] : [];
  })];
}

function runProperties(model, run, mark) {
  return model.children(model.child(run, "rPr")).flatMap((property) => {
    const name = property.localName;
    if ((mark === "bold" && name === "bCs") || (mark === "italic" && name === "iCs")) return [];
    if (["b", "i", "strike"].includes(name)) {
      return [[name, !["0", "false", "off"].includes(model.attr(property, "val"))]];
    }
    return [elementShape(property)];
  });
}

function paragraphShape(xml, index, mark) {
  const model = wordFormatting(xml);
  const paragraph = model.nodes[index];
  if (!paragraph || paragraph.parentElement !== model.body) return null;
  const runs = [];
  for (const node of paragraph.children) {
    if (node.namespaceURI !== model.ns || !["pPr", "r"].includes(node.localName)) return null;
    if (node.localName === "pPr") continue;
    if (Array.from(node.children).some((child) => child.namespaceURI !== model.ns || !["t", "rPr"].includes(child.localName))) return null;
    if (Array.from(model.child(node, "rPr")?.children ?? []).some((child) => child.namespaceURI !== model.ns)) return null;
    const text = wordRunText(model, node).map((slot) => slot.textContent).join("");
    const key = JSON.stringify([attributes(node), runProperties(model, node, mark)]);
    const previous = runs.at(-1);
    if (previous?.key === key && previous.text && text) previous.text += text;
    else runs.push({ key, text });
  }
  return JSON.stringify([attributes(paragraph), elementShape(model.child(paragraph, "pPr")), runs]);
}

export function wordEngineOperation(xml, operation) {
  const model = wordFormatting(xml);
  const nodes = model.nodes;
  const node = nodes[operation.index];
  if (node?.parentElement !== model.body || operation.styleId === "") return null;
  if (["bCs", "iCs", "rtl", "cs"].some((name) => node.getElementsByTagNameNS(model.ns, name).length)) return null;
  const bodyParagraphs = model.children(model.body).filter((element) => element.localName === "p");
  const paragraphs = bodyParagraphs.map((paragraph) => Array.from(paragraph.getElementsByTagNameNS(model.ns, "t"))
    .map((text) => text.textContent).join(""));
  const position = bodyParagraphs.indexOf(node);
  if (!SIMPLE_TEXT.test(paragraphs[position]) || !paragraphShape(xml, operation.index, operation.mark)) return null;
  return { ...operation, position, paragraphs };
}

export function mergeWordEngineParagraph(original, expected, output, operation) {
  const index = operation.index;
  const shape = paragraphShape(output, index, operation.mark);
  if (!shape || shape !== paragraphShape(expected, index, operation.mark)) return null;
  const before = editableParagraphs(original).find((paragraph) => paragraph.index === index);
  const after = editableParagraphs(output).find((paragraph) => paragraph.index === index);
  if (!before || !after || before.text !== after.text || before.revisions || after.revisions) return null;
  const model = wordFormatting(output);
  const serialized = new XMLSerializer().serializeToString(model.nodes[index]);
  return original.slice(0, before.start) + serialized + original.slice(before.end);
}
