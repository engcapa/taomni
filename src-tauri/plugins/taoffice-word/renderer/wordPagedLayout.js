import { wordTextBoxesOnPages } from "./wordPageLayout.js";

export function applyWordPageMap(document, natural, result, edits) {
  const sourceCount = natural.source.length;
  const last = result.order[sourceCount];
  // The measurement engine can add an empty paragraph after a terminal table.
  const addsTrailingParagraph = result.order.length === sourceCount + 1
    && natural.source.at(-1)?.localName === "tbl" && last.kind === "paragraph" && last.text === "";
  if ((!addsTrailingParagraph && sourceCount !== result.order.length) || !result.pages.length) return null;
  const pages = Array.from(result.pages, () => []);
  const sections = result.pages.map(({ section }) => section);
  if (sections.some((section) => !Number.isInteger(section) || !natural.sectionStyles[section])) return null;
  const locations = new Map();
  let lastPage = 0;
  let lastIndex = -1;
  for (const { page, index, rect } of result.blocks) {
    if (!pages[page] || page < lastPage || index <= lastIndex || index >= result.order.length
      || !Object.values(rect).every(Number.isFinite)) return null;
    if (index === sourceCount && page !== lastPage) return null;
    locations.set(index, page);
    lastPage = page;
    lastIndex = index;
  }
  let previousPage = -1;
  for (const naturalPage of natural.pages) {
    const firstPage = locations.get(naturalPage[0]?.order);
    if (firstPage === undefined || firstPage <= previousPage) return null;
    for (const block of naturalPage) {
      const source = natural.source[block.order];
      const expected = result.order[block.order];
      const page = locations.get(block.order);
      if (!source || !expected || expected.kind !== block.kind || page === undefined) return null;
      if (block.kind === "paragraph") {
        const text = edits.get(block.paragraph?.id) ?? block.text;
        if (source.localName !== "p" || text !== expected.text) return null;
      } else if (source.localName !== "tbl") return null;
      pages[page].push(block);
      previousPage = page;
    }
  }
  const textBoxes = wordTextBoxesOnPages(document, pages, sections);
  return { ...natural, pages, sections, textBoxes, measured: true };
}
