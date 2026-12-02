import { insertWordPictures } from "./wordPictures.js";
import { wordFindPieces } from "./wordFindText.js";
import { wordCharacterStyle } from "./wordTypography.js";
import { MAX_PARAGRAPH_LENGTH, validWordTextBoundary } from "./wordXml.js";

function appendWordText(container, text, matches, activeMatch) {
  const owner = container.ownerDocument;
  for (const { text: fragment, index } of wordFindPieces(text, matches)) {
    if (index == null) {
      container.append(fragment);
    } else {
      const mark = owner.createElement("mark");
      mark.dataset.wordFindHit = "";
      if (index === activeMatch) mark.dataset.wordFindCurrent = "";
      mark.textContent = fragment;
      container.append(mark);
    }
  }
}

export function renderWordParagraph(editor, value, runs, matches, activeMatch, pictures) {
  const owner = editor.ownerDocument;
  const content = owner.createDocumentFragment();
  if (!value) {
    content.append(owner.createElement("br"));
  } else if (!runs.length) {
    appendWordText(content, value, matches, activeMatch);
  } else {
    let end = 0;
    for (const { text, marks } of runs) {
      const start = end;
      end += text.length;
      const span = owner.createElement("span");
      Object.assign(span.style, wordCharacterStyle(marks));
      if (marks.bold) span.dataset.wordBold = "";
      const local = matches?.filter((match) => start < match.end && match.start < end)
        .map((match) => ({ ...match, start: Math.max(0, match.start - start), end: Math.min(text.length, match.end - start) }));
      appendWordText(span, text, local, activeMatch);
      content.append(span);
    }
  }
  editor.replaceChildren(content);
  insertWordPictures(editor, pictures);
}

export function normalizeWordParagraphInput(text) {
  return text.replace(/[\r\n]+$/u, "").replace(/[\r\n\t]+/gu, " ");
}

export function wordParagraphPaste(value, { start, end }, input) {
  const available = MAX_PARAGRAPH_LENGTH - value.length + end - start;
  const normalized = normalizeWordParagraphInput(input);
  let size = Math.min(available, normalized.length);
  if (!validWordTextBoundary(normalized, size)) size--;
  const text = normalized.slice(0, size);
  return { next: value.slice(0, start) + text + value.slice(end), caret: start + text.length };
}
