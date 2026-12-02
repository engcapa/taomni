const maxParagraphCharacters = 50_000;
const graphemeSegmenter = globalThis.Intl?.Segmenter ? new Intl.Segmenter(undefined, { granularity: "grapheme" }) : null;
const inlineContent = "span, a, br, wbr, sub, sup, strong, em, s, u, ins, del";

function characterOffsets(text) {
  const graphemes = graphemeSegmenter?.segment(text);
  if (graphemes) return Array.from(graphemes, ({ index }) => index);
  const offsets = [];
  let position = 0;
  for (const character of text) {
    offsets.push(position);
    position += character.length;
  }
  return offsets;
}

function paragraphCharacters(paragraph) {
  const walker = paragraph.ownerDocument.createTreeWalker(paragraph, NodeFilter.SHOW_TEXT);
  const characters = [];
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    const offsets = [...characterOffsets(node.data), node.length];
    for (let index = 0; index < offsets.length - 1; index++) {
      characters.push({ node, offset: offsets[index], end: offsets[index + 1] });
    }
  }
  return characters;
}

function firstCharacterMatching(characters, readBounds, matches) {
  let left = 0;
  let right = characters.length;
  while (left < right) {
    const middle = Math.floor((left + right) / 2);
    if (matches(readBounds(middle))) right = middle;
    else left = middle + 1;
  }
  return left;
}

export function splitWordPreviewParagraph(paragraph, id, limit, view) {
  if (paragraph.localName !== "p" || paragraph.textContent.length > maxParagraphCharacters) return null;
  const descendants = paragraph.querySelectorAll("*");
  if (descendants.length > 5_000 || [...descendants].some((element) => !element.matches(inlineContent))) return null;
  const characters = paragraphCharacters(paragraph);
  if (characters.length < 2) return null;

  const range = paragraph.ownerDocument.createRange();
  const lineHeight = parseFloat(view.getComputedStyle(paragraph).lineHeight);
  function bounds(index) {
    const { node, offset, end } = characters[index];
    range.setStart(node, offset);
    range.setEnd(node, end);
    return range.getBoundingClientRect();
  }
  const lineBottom = (rect) => rect.bottom + (lineHeight > rect.height ? (lineHeight - rect.height) / 2 : 0);
  let overflow = firstCharacterMatching(characters, bounds, (rect) => lineBottom(rect) > limit + 0.5);
  if (!overflow || overflow >= characters.length) return null;

  const firstTop = bounds(0).top;
  const lastTop = bounds(characters.length - 1).top;
  if (Math.abs(lastTop - bounds(overflow).top) < 1) {
    const precedingTop = bounds(overflow - 1).top;
    const previousLine = firstCharacterMatching(characters, bounds, (rect) => rect.top >= precedingTop - 0.5);
    if (previousLine > 0 && Math.abs(bounds(previousLine - 1).top - firstTop) > 1) overflow = previousLine;
  }
  if (Math.abs(bounds(overflow - 1).top - firstTop) < 1) return null;

  const { node, offset } = characters[overflow];
  range.setStart(node, offset);
  range.setEnd(paragraph, paragraph.childNodes.length);
  const continuation = paragraph.cloneNode(false);
  continuation.removeAttribute("id");
  continuation.dataset.wordFlowContinuation = "";
  continuation.append(range.extractContents());
  for (const element of continuation.querySelectorAll("[id]")) {
    if (paragraph.ownerDocument.getElementById(element.id)) element.removeAttribute("id");
  }
  paragraph.dataset.wordFlowParagraph = continuation.dataset.wordFlowParagraph = id;
  paragraph.dataset.wordFlowContinues = "";
  paragraph.after(continuation);
  return continuation;
}
