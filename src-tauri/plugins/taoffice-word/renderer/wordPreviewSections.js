import { wordSectionStartsPage } from "./wordFormatting.js";
import { inheritWordReferences } from "./wordPageDecorations.js";
import { numberWordSheets } from "./wordPageNumbers.js";

const markerPrefix = "taoffice-word-flow-";
const marker = /^taoffice-word-flow-(\d+)-(\d+)-([01])([01])([01])([01])([01])$/u;

function styleProperty(styles, styleId, property) {
  const seen = new Set();
  while (styleId && !seen.has(styleId)) {
    seen.add(styleId);
    const style = styles.get(styleId);
    const value = style?.paragraphProps?.[property];
    if (value != null) return value;
    styleId = style?.basedOn;
  }
}

export function prepareWordPreviewSections({ documentPart, stylesPart }) {
  const { body } = documentPart;
  const sections = [];
  const styles = new Map(stylesPart?.styles.map((style) => [style.id, style]));
  const defaultStyle = stylesPart?.styles.find((style) => style.target === "p" && style.isDefault)?.id;
  for (const [index, block] of body.children.entries()) {
    if (block.type === "paragraph" || block.type === "table") {
      const property = (name) => block[name] ?? styleProperty(styles, block.styleName ?? defaultStyle, name);
      const before = property("pageBreakBefore") ? 1 : 0;
      const keep = property("keepLines") ? 1 : 0;
      const next = property("keepNext") ? 1 : 0;
      const exact = property("lineSpacing")?.lineRule === "exact" ? 1 : 0;
      const last = block.type === "paragraph" ? block.children?.findLast((run) => run.children?.length)?.children.at(-1) : null;
      const hard = last?.type === "break" && last.break === "page" ? 1 : 0;
      block.className = [block.className, markerPrefix + sections.length + "-" + index + "-" + before + keep + next + hard + exact]
        .filter(Boolean).join(" ");
    }
    if (block.sectionProps) sections.push(block.sectionProps);
  }
  sections.push(body.props);
  for (let index = 1; index < sections.length; index++) {
    const previous = sections[index - 1];
    const current = sections[index];
    current.headerRefs = inheritWordReferences(previous.headerRefs, current.headerRefs);
    current.footerRefs = inheritWordReferences(previous.footerRefs, current.footerRefs);
  }
  return sections;
}

function paper({ pageSize, type }) {
  return { width: pageSize?.width, height: pageSize?.height,
    orientation: pageSize?.orientation ?? "portrait", startType: type };
}

function samePageDecoration(previous, next) {
  const marginNames = ["left", "right", "top", "bottom", "header", "footer", "gutter"];
  return !next.titlePage && next.pageNumber?.start == null
    && marginNames.every((name) => previous.pageMargins?.[name] === next.pageMargins?.[name])
    && ["headerRefs", "footerRefs"].every((name) => {
      const first = previous[name] ?? [];
      const second = next[name] ?? [];
      return first.length === second.length && first.every((reference) =>
        second.some(({ id, type }) => id === reference.id && type === reference.type));
    });
}

export function wordPreviewArticles(page) {
  return [...page.children].filter((element) => element.localName === "article");
}

export function collectWordPreviewSheets(content, sections, className) {
  const pages = [...content.querySelectorAll("." + className + "-wrapper > section." + className)];
  const sheets = [];
  const articleSections = new WeakMap();
  const rules = new WeakMap();
  let priorSection = 0;
  let endsWithBreak = false;
  for (const [pageIndex, page] of pages.entries()) {
    const articles = wordPreviewArticles(page);
    let section = pages.length === sections.length ? pageIndex : priorSection;
    for (const article of articles) {
      let markedSection;
      for (const block of article.children) {
        const name = [...block.classList].find((className) => marker.test(className));
        if (!name) continue;
        const [, number, id, before, keep, next, hard, exact] = name.match(marker);
        markedSection ??= Number(number);
        rules.set(block, { id, before: before === "1", keep: keep === "1", next: next === "1", hard: hard === "1" });
        if (exact === "1") block.dataset.wordFlowExactSpacing = "";
        block.classList.remove(name);
        if (!block.classList.length) block.removeAttribute("class");
      }
      section = markedSection ?? section;
      articleSections.set(article, section);
    }

    const first = articles[0];
    const headSection = articleSections.get(first) ?? section;
    const prior = sheets.at(-1);
    const previous = sections[priorSection];
    const next = sections[headSection];
    if (first && prior && previous && next && headSection !== priorSection && !endsWithBreak
      && !rules.get(first.firstElementChild)?.before
      && !wordSectionStartsPage(paper(previous), paper(next)) && samePageDecoration(previous, next)
      && !prior.page.querySelector(":scope > ol") && !page.querySelector(":scope > ol")) {
      prior.page.append(...articles);
      page.remove();
    } else {
      sheets.push({ page, section: headSection });
    }
    priorSection = section;
    endsWithBreak = !!rules.get(articles.at(-1)?.lastElementChild)?.hard;
  }
  return { sheets, articleSections, rules };
}

export function numberWordPreviewSheets(sheets, sections) {
  const numbered = numberWordSheets(sheets, sections.map(({ pageNumber, type }) => ({
    startType: type, start: Number.isSafeInteger(pageNumber?.start) && pageNumber.start >= 0 ? pageNumber.start : null,
    format: pageNumber?.format,
  })));
  for (const [index, entry] of numbered.entries()) {
    if (entry.blank) {
      const filler = entry.page.cloneNode(false);
      filler.dataset.parityBlank = "true";
      numbered[index + 1].page.before(filler);
      entry.page = filler;
    }
    entry.page.dataset.page = index + 1;
  }
  return numbered.map((entry) => ({ ...entry, section: sections[entry.section] }));
}
