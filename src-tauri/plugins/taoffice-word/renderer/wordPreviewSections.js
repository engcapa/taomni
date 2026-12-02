import { wordSectionStartsPage } from "./wordFormatting.js";
import { inheritWordReferences } from "./wordPageDecorations.js";
import { numberWordSheets } from "./wordPageNumbers.js";

const sectionMarker = "taoffice-word-section-marker-";

// docx-preview lays out each section separately. Its parsed part still exposes
// the section starts and relationship references needed by the reading view.
export function prepareWordPreviewSections({ documentPart }, alternate) {
  const { body } = documentPart;
  const sections = body.children.flatMap((block) => block.sectionProps ? [block.sectionProps] : []);
  sections.push(body.props);
  if (sections.length > 1
    && (alternate || sections.some(({ type, titlePage, pageNumber }) => titlePage || pageNumber || type === "oddPage" || type === "evenPage"))) {
    // A section can produce more than one sheet after an explicit page break.
    // docx-preview copies the paragraph class when it splits the paragraph.
    let section = 0;
    for (const block of body.children) {
      if (block.type === "paragraph" || block.type === "table") {
        block.className = [block.className, sectionMarker + section].filter(Boolean).join(" ");
      }
      if (block.sectionProps) section++;
    }
  }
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
  return !next.titlePage && marginNames.every((name) => previous.pageMargins?.[name] === next.pageMargins?.[name])
    && ["headerRefs", "footerRefs"].every((name) => {
      const first = previous[name] ?? [];
      const second = next[name] ?? [];
      return first.length === second.length && first.every((reference) =>
        second.some(({ id, type }) => id === reference.id && type === reference.type));
    });
}

function previewSectionIndex(page) {
  let index;
  for (const block of page.querySelectorAll(`:scope > article > [class*="${sectionMarker}"]`)) {
    const marker = [...block.classList].find((name) => name.startsWith(sectionMarker));
    if (!marker) continue;
    index ??= Number(marker.slice(sectionMarker.length));
    block.classList.remove(marker);
    if (!block.classList.length) block.removeAttribute("class");
  }
  return index;
}

function appendContinuation(page, candidate) {
  const article = page.querySelector(":scope > article:last-of-type");
  const continuation = candidate.querySelector(":scope > article");
  if (!article || !continuation) return false;
  article.style.marginBottom = "0";
  article.after(continuation);
  candidate.remove();
  return true;
}

export function layoutWordPreviewSections(content, sections, className) {
  const pages = [...content.querySelectorAll(`.${className}-wrapper > section.${className}`)];
  const indices = pages.map(previewSectionIndex);
  const layout = [];
  const onePageEach = pages.length === sections.length;
  let page;
  let section = 0;
  for (const [index, candidate] of pages.entries()) {
    const sectionIndex = indices[index] ?? (onePageEach ? index : section);
    const next = sections[sectionIndex];
    const previous = sections[section];
    const continuous = page && previous && next && previous !== next && onePageEach
      && !wordSectionStartsPage(paper(previous), paper(next)) && samePageDecoration(previous, next);
    if (!continuous || page.querySelector(":scope > ol") || candidate.querySelector(":scope > ol")
      || !appendContinuation(page, candidate)) {
      layout.push({ page: candidate, section: sectionIndex });
      page = candidate;
    }
    section = sectionIndex;
  }
  const numbered = numberWordSheets(layout, sections.map(({ pageNumber, type }) => ({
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
