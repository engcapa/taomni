import { wordSectionNeedsBlankPage, wordSectionStartsPage } from "./wordFormatting.js";

const sectionMarker = "taoffice-word-section-marker-";

function inheritedReferences(previous, current) {
  const refs = new Map(previous?.map((reference) => [reference.type, reference]));
  for (const reference of current ?? []) refs.set(reference.type, reference);
  return [...refs.values()];
}

// docx-preview lays out each section separately. Its parsed part still exposes
// the section starts and relationship references needed by the reading view.
export function prepareWordPreviewSections({ documentPart }) {
  const { body } = documentPart;
  const sections = body.children.flatMap((block) => block.sectionProps ? [block.sectionProps] : []);
  sections.push(body.props);
  if (sections.length < 2) return [];
  if (sections.some(({ type }) => type === "oddPage" || type === "evenPage")) {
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
    current.headerRefs = inheritedReferences(previous.headerRefs, current.headerRefs);
    current.footerRefs = inheritedReferences(previous.footerRefs, current.footerRefs);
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
  if (sections.length < 2) return;
  const pages = [...content.querySelectorAll(`.${className}-wrapper > section.${className}`)];
  const indices = pages.map(previewSectionIndex);
  if (indices.every((index) => index === undefined) && pages.length !== sections.length) return;
  let page;
  let section;
  let number = 0;
  for (const [index, candidate] of pages.entries()) {
    const next = sections[indices[index] ?? (pages.length === sections.length ? index : section)];
    const previous = sections[section];
    if (page && previous && next && previous !== next) {
      if (wordSectionNeedsBlankPage(next.type, number + 1)) {
        const filler = page.cloneNode(false);
        filler.dataset.parityBlank = "true";
        filler.dataset.page = ++number;
        candidate.before(filler);
      } else if (pages.length === sections.length && !wordSectionStartsPage(paper(previous), paper(next))
        && samePageDecoration(previous, next) && !page.querySelector(":scope > ol") && !candidate.querySelector(":scope > ol")
        && appendContinuation(page, candidate)) {
        section = indices[index] ?? index;
        continue;
      }
    }
    candidate.dataset.page = ++number;
    page = candidate;
    section = indices[index] ?? (pages.length === sections.length ? index : section);
  }
}
