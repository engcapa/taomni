import { wordSectionStartsPage } from "./wordFormatting.js";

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

export function mergeWordPreviewSections(content, sections, className) {
  if (sections.length < 2) return;
  const pages = [...content.querySelectorAll(`.${className}-wrapper > section.${className}`)];
  // Extra pages from deliberate breaks cannot be matched to section ordinals.
  if (pages.length !== sections.length) return;
  let page = pages[0];
  for (let index = 1; index < sections.length; index++) {
    const previous = sections[index - 1];
    const next = sections[index];
    const candidate = pages[index];
    if (wordSectionStartsPage(paper(previous), paper(next)) || !samePageDecoration(previous, next)
      || page.querySelector(":scope > ol") || candidate.querySelector(":scope > ol")) {
      page = candidate;
      continue;
    }
    const article = page.querySelector(":scope > article:last-of-type");
    const continuation = candidate.querySelector(":scope > article");
    if (!article || !continuation) {
      page = candidate;
      continue;
    }
    article.style.marginBottom = "0";
    article.after(continuation);
    candidate.remove();
  }
}
