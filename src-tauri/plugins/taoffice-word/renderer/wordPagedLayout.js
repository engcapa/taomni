import { wordTextBoxesOnPages } from "./wordPageLayout.js";

export function applyWordPageMap(document, natural, result, edits) {
  if (natural.source.length !== result.order.length || !result.pages.length) return null;
  const pages = Array.from(result.pages, () => []);
  const sections = result.pages.map(({ section }) => section);
  if (sections.some((section) => !Number.isInteger(section) || section < 0)) return null;
  const locations = new Map();
  let lastPage = 0;
  let lastIndex = -1;
  for (const { page, index, rect } of result.blocks) {
    if (!pages[page] || page < lastPage || index <= lastIndex || index >= result.order.length
      || !Object.values(rect).every(Number.isFinite)) return null;
    locations.set(index, page);
    lastPage = page;
    lastIndex = index;
  }
  for (const block of natural.pages.flat()) {
    const source = natural.source[block.order];
    const expected = result.order[block.order];
    const page = locations.get(block.order);
    if (!source || !expected || expected.kind !== block.kind || page === undefined) return null;
    if (block.kind === "paragraph") {
      const text = edits.get(block.paragraph?.id) ?? block.text;
      if (source.localName !== "p" || text !== expected.text) return null;
    } else if (source.localName !== "tbl") return null;
    pages[page].push(block);
  }
  const textBoxes = wordTextBoxesOnPages(document, pages, sections);
  return { ...natural, pages, sections, textBoxes, measured: true };
}
