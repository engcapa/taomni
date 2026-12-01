import { validWordText } from "./wordXml.js";

const MAX_MATCHES = 2000;

export function wordFindPieces(text, matches) {
  if (!matches?.length) return [{ text }];
  const pieces = [];
  let from = 0;
  for (const { start, end, index } of matches) {
    if (from !== start) pieces.push({ text: text.slice(from, start) });
    pieces.push({ text: text.slice(start, end), start, index });
    from = end;
  }
  if (from < text.length) pieces.push({ text: text.slice(from) });
  return pieces;
}

export function findWordText(blocks, query) {
  const matches = [];
  if (!query) return { matches, truncated: false };
  const pattern = new RegExp(query.replace(/[.*+?^$(){}|[\]\\]/g, "\\$&"), "giu");
  for (const block of blocks) {
    for (const match of block.text.matchAll(pattern)) {
      if (matches.length === MAX_MATCHES) return { matches, truncated: true };
      matches.push({ block, start: match.index, end: match.index + match[0].length, index: matches.length });
    }
  }
  return { matches, truncated: false };
}

export function groupWordMatches(matches) {
  const grouped = new Map();
  for (const match of matches) {
    const block = match.block.anchor;
    const entries = grouped.get(block);
    if (entries) entries.push(match);
    else grouped.set(block, [match]);
  }
  return grouped;
}

export function replaceWordMatches(matches, replacement, edits) {
  const next = new Map(edits);
  let replaced = 0;
  for (const group of groupWordMatches(matches).values()) {
    const { paragraph, text } = group[0].block;
    if (!paragraph || paragraph.revisions) continue;
    let previous = 0;
    const pieces = [];
    for (const { start, end } of group) {
      pieces.push(text.slice(previous, start), replacement);
      if (text.slice(start, end) !== replacement) replaced++;
      previous = end;
    }
    pieces.push(text.slice(previous));
    const value = pieces.join("");
    if (!validWordText(value)) return null;
    if (value === paragraph.text) next.delete(paragraph.id);
    else next.set(paragraph.id, value);
  }
  return { edits: next, replaced };
}

export function wordEditingSearchBlocks(pages, edits) {
  function blockText(block) {
    if (block.kind === "table") return block.rows.flatMap((row) => row.flatMap((cell) => cell.blocks.flatMap(blockText)));
    if (block.kind !== "paragraph") return [];
    const { paragraph } = block;
    return [{ anchor: block, paragraph, text: edits.get(paragraph?.id) ?? block.text }];
  }
  return pages.flatMap((page) => page.flatMap(blockText));
}
