import { twips } from "./wordFormatting.js";

const legacyBullets = new Map([["\uf0b7", "•"], ["\uf0a7", "▪"], ["\uf0d8", "➢"]]);

// Resolve a paragraph's bullet independently of its editable run text. The bullet
// participates in page layout but never becomes part of the caret or saved text.
export function wordBulletLayout(parts, model, styles) {
  const result = new Map();
  const bytes = parts["word/numbering.xml"];
  if (!bytes) return result;
  const { child, children, attr } = model;
  const root = new DOMParser().parseFromString(new TextDecoder().decode(bytes), "application/xml").documentElement;
  const abstracts = new Map();
  const lists = new Map();
  for (const element of children(root)) {
    if (element.localName === "abstractNum") abstracts.set(attr(element, "abstractNumId"), element);
    if (element.localName === "num") lists.set(attr(element, "numId"), element);
  }
  for (const [index, paragraph] of model.nodes.entries()) {
    const direct = child(paragraph, "pPr");
    const style = attr(child(direct, "pStyle"), "val") ?? styles.normal;
    const layers = [...styles.styleProperties(style, "pPr"), direct];
    const properties = layers.map(layer => child(layer, "numPr")).filter(Boolean);
    if (!properties.length) continue;
    const id = properties.map(num => attr(child(num, "numId"), "val")).filter(Boolean).at(-1);
    const list = lists.get(id);
    if (!list || id === "0") continue;
    const level = properties.map(num => attr(child(num, "ilvl"), "val")).filter(Boolean).at(-1) ?? "0";
    const abstract = abstracts.get(attr(child(list, "abstractNumId"), "val"));
    const byLevel = (parent, name) => children(parent).find(node => node.localName === name && attr(node, "ilvl") === level);
    const base = byLevel(abstract, "lvl");
    const override = child(byLevel(list, "lvlOverride"), "lvl");
    const setting = name => attr(child(override, name), "val") ?? attr(child(base, name), "val");
    if (setting("numFmt") !== "bullet") continue;
    const glyph = setting("lvlText");
    if (!glyph) continue;
    const indents = [child(base, "pPr"), child(override, "pPr"), ...layers]
      .map(layer => child(layer, "ind")).filter(Boolean);
    let indent = 0;
    let hanging = 0;
    for (const node of indents) {
      indent = twips(attr(node, "start") ?? attr(node, "left"), indent, -31680, 31680);
      hanging = twips(attr(node, "hanging"), hanging, 0, 31680);
    }
    result.set(index, { glyph: legacyBullets.get(glyph) ?? glyph, indent, hanging });
  }
  return result;
}
