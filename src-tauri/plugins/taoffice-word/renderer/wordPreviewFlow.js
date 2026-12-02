import { splitWordPreviewParagraph } from "./wordPreviewLines.js";
import { wordPreviewArticles } from "./wordPreviewSections.js";

const maxSheets = 200;
const flowStyle = [
  "section.taoffice-word-page > article { display: flow-root }",
  "section.taoffice-word-page > article:not(:last-of-type) { margin-bottom: 0 }",
  ".taoffice-word-page p[data-word-flow-exact-spacing] > span { line-height: 0 }",
  ".taoffice-word-page p[data-word-flow-continuation] { margin-top: 0 !important; text-indent: 0 !important }",
  ".taoffice-word-page p[data-word-flow-continuation]::before { content: none !important }",
  ".taoffice-word-page p[data-word-flow-continues] { margin-bottom: 0 !important }",
].join("\n");

export { flowStyle as wordPreviewFlowStyle };

function overflowingBlock(page, view, rules) {
  const articles = wordPreviewArticles(page);
  const style = view.getComputedStyle(page);
  const paper = parseFloat(style.minHeight);
  const bottom = parseFloat(style.paddingBottom);
  const space = paper - parseFloat(style.paddingTop) - bottom;
  if (!Number.isFinite(space) || space <= 0 || page.querySelector(":scope > ol")
    || articles.some((article) => Number(view.getComputedStyle(article).columnCount) > 1)) return null;
  const limit = page.getBoundingClientRect().top + paper - bottom;
  let before;
  let kept;
  for (const article of articles) {
    for (const element of article.children) {
      const blockRule = rules.get(element);
      const { height, bottom: end } = element.getBoundingClientRect();
      if (end > limit + 0.5) {
        if (kept && kept.before && end - kept.element.getBoundingClientRect().top <= space + 0.5) return kept.element;
        if (element.localName === "p" && (!blockRule?.keep || (!before && height > space))) {
          const id = blockRule?.id ?? element.dataset.wordFlowParagraph;
          const continuation = id == null ? null : splitWordPreviewParagraph(element, id, limit, view);
          if (continuation) {
            rules.set(continuation, blockRule);
            return continuation;
          }
        }
        if (before) return element;
      }
      if (blockRule?.next) kept ??= { before, element };
      else kept = null;
      before = element;
    }
  }
  return null;
}

function continueOnNextSheet(page, block, articleSections) {
  const article = block.parentElement;
  const section = articleSections.get(article);
  const continuation = article.cloneNode(false);
  articleSections.set(continuation, section);
  while (block.nextSibling) continuation.append(block.nextSibling);
  continuation.prepend(block);

  const sheet = page.cloneNode(false);
  sheet.append(continuation);
  while (article.nextElementSibling?.localName === "article") sheet.append(article.nextElementSibling);
  if (!article.childNodes.length) article.remove();
  page.after(sheet);
  return { page: sheet, section };
}

export function flowWordPreviewSheets({ sheets, articleSections, rules }) {
  const view = sheets[0]?.page.ownerDocument.defaultView;
  if (!view) return sheets;
  const result = [];
  let remaining = Math.max(0, maxSheets - sheets.length);
  for (let sheet of sheets) {
    result.push(sheet);
    while (remaining > 0) {
      const overflow = overflowingBlock(sheet.page, view, rules);
      if (!overflow) break;
      sheet = continueOnNextSheet(sheet.page, overflow, articleSections);
      result.push(sheet);
      remaining--;
    }
  }
  return result;
}
