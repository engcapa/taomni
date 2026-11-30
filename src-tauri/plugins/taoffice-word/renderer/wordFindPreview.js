import { groupWordMatches } from "./wordFindText.js";

function textNodes(paragraph) {
  const walker = paragraph.ownerDocument.createTreeWalker(paragraph, NodeFilter.SHOW_TEXT);
  const nodes = [];
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    if (node.parentElement.closest("p") === paragraph && node.data.length) nodes.push(node);
  }
  return nodes;
}

export function wordPreviewSearchBlocks(document) {
  return Array.from(document?.querySelectorAll("section.taoffice-word-page article p") ?? [], (anchor) => ({
    anchor, text: textNodes(anchor).map((node) => node.data).join(""),
  }));
}

// Split only text nodes in the reading iframe. Inline formatting, links and
// layout elements stay in their original positions even across matched runs.
export function highlightWordPreview(matches) {
  const marks = new Map();
  for (const [paragraph, group] of groupWordMatches(matches)) {
    const owner = paragraph.ownerDocument;
    let offset = 0;
    let index = 0;
    for (const node of textNodes(paragraph)) {
      const text = node.data;
      const boundary = offset + text.length;
      const fragment = owner.createDocumentFragment();
      let previous = 0;
      while (index < group.length && group[index].start < boundary) {
        const match = group[index];
        const start = Math.max(0, match.start - offset);
        const end = Math.min(text.length, match.end - offset);
        const mark = owner.createElement("mark");
        mark.dataset.wordFindHit = "";
        mark.textContent = text.slice(start, end);
        fragment.append(text.slice(previous, start), mark);
        const parts = marks.get(match.index);
        if (parts) parts.push(mark);
        else marks.set(match.index, [mark]);
        previous = end;
        if (match.end > boundary) break;
        index++;
      }
      if (fragment.childNodes.length) {
        fragment.append(text.slice(previous));
        node.replaceWith(fragment);
      }
      offset = boundary;
    }
  }
  return {
    marks,
    clear() {
      const parents = new Set();
      for (const parts of marks.values()) {
        for (const mark of parts) {
          parents.add(mark.parentNode);
          mark.replaceWith(mark.textContent);
        }
      }
      for (const parent of parents) parent?.normalize();
    },
  };
}
