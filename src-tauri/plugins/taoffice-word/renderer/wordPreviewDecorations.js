import { renderDocument } from "docx-preview";
import { wordPageDecorationType } from "./wordPageDecorations.js";
import { renderWordFieldValues } from "./wordPageFields.js";

function placeDecoration(sheet, template, kind, fields, total) {
  const { page, section: { pageMargins: margins } } = sheet;
  const node = template?.querySelector(`:scope > ${kind}`)?.cloneNode(true);
  if (!node) return;
  const inset = margins?.[kind];
  const edge = kind === "header" ? margins?.top : margins?.bottom;
  if (inset && edge) {
    node.style[kind === "header" ? "marginTop" : "marginBottom"] = `calc(${inset} - ${edge})`;
    node.style.minHeight = `calc(${edge} - ${inset})`;
  }
  renderWordFieldValues(node, fields, sheet, total);
  if (kind === "header") page.prepend(node);
  else page.append(node);
}

export async function renderWordPreviewDecorations(file, options, layout, alternate, fields) {
  const variants = new Map();
  for (const entry of layout) {
    const { section, firstOfSection, number, blank } = entry;
    if (!section || blank) continue;
    const type = wordPageDecorationType({ titlePage: section.titlePage, alternate, firstOfSection, pageNumber: number });
    const header = section.headerRefs?.find((reference) => reference.type === type);
    const footer = section.footerRefs?.find((reference) => reference.type === type);
    if (!header && !footer) continue;
    const key = JSON.stringify([header?.id, footer?.id]);
    if (!variants.has(key)) {
      variants.set(key, {
        props: {
          headerRefs: header ? [{ ...header, type: "default" }] : [],
          footerRefs: footer ? [{ ...footer, type: "default" }] : [],
        },
        pages: [],
      });
    }
    variants.get(key).pages.push(entry);
  }
  if (!variants.size) return;

  // A small temporary body lets the same renderer load the chosen real header
  // and footer parts, including their tables, styles and image relationships.
  const templates = [...variants.values()];
  const originalBody = file.documentPart.body;
  file.documentPart.body = {
    ...originalBody,
    children: templates.map(({ props }, index) => ({
      type: "paragraph", children: [], sectionProps: index + 1 < templates.length ? props : undefined,
    })),
    props: templates.at(-1).props,
  };
  try {
    const nodes = await renderDocument(file, { ...options, renderFootnotes: false, renderEndnotes: false });
    const wrapper = nodes.find((node) => node.classList?.contains(options.className + "-wrapper"));
    for (const [index, { pages }] of templates.entries()) {
      const template = wrapper?.children[index];
      for (const sheet of pages) {
        placeDecoration(sheet, template, "header", fields, layout.length);
        placeDecoration(sheet, template, "footer", fields, layout.length);
      }
    }
  } finally {
    file.documentPart.body = originalBody;
  }
}
