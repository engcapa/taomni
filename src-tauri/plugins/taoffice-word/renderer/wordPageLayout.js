import {
  alignmentKey, indentKey, orientationKey, paragraphFormatting, sectionPaper, spacingKey, twips, TWIPS_PER_INCH,
  wordFormatting, wordSectionStartsPage,
} from "./wordFormatting.js";
import { wordPageDecorationType } from "./wordPageDecorations.js";
import { numberWordSheets, wordSectionNumbers } from "./wordPageNumbers.js";

// The editor retains document order, including identical text in different cells.
// Only paragraphs approved by the package reader receive an editing control.
export function wordPageLayout(document, model = wordFormatting(document.xml), edits = new Map()) {
  const { ns, children: wordChildren, child, attr, body, nodes: paragraphs, sectionLookup } = model;
  const indices = new Map(paragraphs.map((paragraph, index) => [paragraph, index]));
  const editable = new Map(document.paragraphs.map(paragraph => [paragraphs[paragraph.index], paragraph]));
  const bodyBoxes = document.textBoxes?.get("word/document.xml") ?? [];
  const boxContent = new Set(bodyBoxes.flatMap(({ blockIndices }) => blockIndices));
  function bodyText(tag) {
    for (let node = tag.parentElement; node; node = node.parentElement) {
      if (indices.has(node)) return !boxContent.has(indices.get(node));
    }
    return true;
  }

  function contentChildren(node) {
    return wordChildren(node).flatMap(item => item.localName === "sdt"
      ? contentChildren(child(item, "sdtContent")) : [item]);
  }

  function blocks(node) {
    return contentChildren(node).flatMap((item, order) => {
      if (item.localName === "p") {
        const paragraph = editable.get(item);
        const properties = child(item, "pPr");
        const style = properties && attr(child(properties, "pStyle"), "val");
        const alignment = properties && attr(child(properties, "jc"), "val");
        const heading = /^(?:Title|Heading[1-6])$/i.test(style || "");
        const text = paragraph?.text ?? Array.from(item.getElementsByTagNameNS(ns, "t"))
          .filter(bodyText).map((tag) => tag.textContent).join("");
        const block = { kind: "paragraph", paragraph, text, heading, section: sectionLookup.get(item),
          order,
          index: indices.get(item),
          align: wordCssAlignment(alignment) };
        if (node !== body) return [block];
        const breakBefore = properties && child(properties, "pageBreakBefore");
        const prefix = breakBefore && !["0", "false", "off"].includes(attr(breakBefore, "val"))
          ? [{ kind: "breakBefore", section: block.section }] : [];
        if (paragraph || ![...item.getElementsByTagNameNS(ns, "br")].some(tag => attr(tag, "type") === "page")) {
          return [...prefix, block];
        }
        let fragment = "";
        for (const tag of item.getElementsByTagNameNS(ns, "*")) {
          if (tag.localName === "t" && bodyText(tag)) fragment += tag.textContent;
          if (tag.localName === "br" && attr(tag, "type") === "page") {
            if (fragment) prefix.push({ ...block, text: fragment });
            prefix.push({ kind: "pageBreak", section: block.section });
            fragment = "";
          }
        }
        if (fragment) prefix.push({ ...block, text: fragment });
        return prefix;
      }
      if (item.localName === "tbl") {
        const rows = contentChildren(item).filter(tag => tag.localName === "tr").map(row =>
          contentChildren(row).filter(tag => tag.localName === "tc").map(cell => {
            const props = child(cell, "tcPr");
            const span = props && Number(attr(child(props, "gridSpan"), "val"));
            return { span: Number.isInteger(span) && span > 0 && span <= 63 ? span : 1, blocks: blocks(cell) };
          }));
        const first = item.getElementsByTagNameNS(ns, "p")[0];
        return [{ kind: "table", rows, section: sectionLookup.get(first), order }];
      }
      return [];
    });
  }
  if (!body) return { pages: [], paper: {}, sectionStyles: [], sections: [], formatting: [], parityFillers: new Set() };
  const papers = model.sections.map((_, index) => sectionPaper(model, index, edits.get(orientationKey(index))));
  const sectionStyles = papers.map((paper) => paperStyle(model, paper));
  const pages = [[]];
  const sections = [0];
  let activeSection = 0;
  for (const block of blocks(body)) {
    if (block.section != null && block.section !== activeSection) {
      const next = papers[block.section];
      if (wordSectionStartsPage(papers[activeSection], next)) {
        if (pages.at(-1).length) {
          pages.push([]);
          sections.push(sections.at(-1));
        }
      }
      activeSection = block.section;
      if (!pages.at(-1).length) sections[sections.length - 1] = activeSection;
    }
    const page = pages.at(-1);
    if (block.kind === "pageBreak" || block.kind === "breakBefore") {
      if (block.kind === "pageBreak" || page.length) {
        pages.push([]);
        sections.push(activeSection);
      }
    } else {
      page.push(block);
    }
  }
  const formatting = paragraphs.map((_, index) => paragraphFormatting(model, index));
  const source = wordChildren(body).filter((node) => node.localName !== "sectPr");
  const sectionNumbers = wordSectionNumbers(model);
  const sheets = wordEditorSheets(document, pages, sections, sectionNumbers);
  return { ...sheets, sectionStyles, sectionNumbers, formatting, source, paper: sectionStyles[sheets.sections[0]] };
}

export function wordEditorSheets(document, pages, sections, sectionNumbers) {
  const bodyBoxes = document.textBoxes?.get("word/document.xml") ?? [];
  const seen = new Set();
  function anchors(block) {
    return block.kind === "table" ? block.rows.flatMap((row) => row.flatMap((cell) => cell.blocks.flatMap(anchors))) : [block.index];
  }

  const sheets = numberWordSheets(pages.map((blocks, index) => ({ blocks, section: sections[index] })), sectionNumbers);
  const parityFillers = new Set();
  const textBoxes = [];
  const decorations = [];
  for (const [index, sheet] of sheets.entries()) {
    if (sheet.blank) {
      parityFillers.add(index);
      textBoxes.push([]);
      decorations.push(null);
      continue;
    }
    const { blocks, section, number } = sheet;
    const owning = new Set(blocks.flatMap(anchors));
    const page = bodyBoxes.filter(({ anchor }) => owning.has(anchor));
    const paper = document.decorations?.sections[section];
    const type = wordPageDecorationType({ titlePage: paper?.titlePage, alternate: document.decorations?.alternate,
      firstOfSection: !seen.has(section), pageNumber: number });
    seen.add(section);
    for (const block of blocks) seen.add(block.section);
    const header = paper?.headerRefs.find((reference) => reference.type === type)?.path;
    const footer = paper?.footerRefs.find((reference) => reference.type === type)?.path;
    textBoxes.push([...page, ...(document.textBoxes?.get(header) ?? [])]);
    decorations.push({
      header: document.pageFields?.get(header), footer: document.pageFields?.get(footer),
    });
  }
  return {
    pages: sheets.map(({ blank, blocks }) => blank ? [] : blocks), sections: sheets.map(({ section }) => section),
    pageNumbers: sheets, parityFillers, textBoxes, decorations,
  };
}

export function wordPaperStyle(model, section, edit) {
  return paperStyle(model, sectionPaper(model, section, edit));
}

function paperStyle(model, { width, height, margin, orientation }) {
  const inches = (amount) => amount / TWIPS_PER_INCH + "in";
  const inset = (name, maximum) => inches(twips(model.attr(margin, name), TWIPS_PER_INCH, 0, maximum));
  return {
    orientation, width: inches(width), minHeight: inches(height),
    paddingTop: inset("top", height / 2), paddingRight: inset("right", width / 2),
    paddingBottom: inset("bottom", height / 2), paddingLeft: inset("left", width / 2),
    "--taoffice-word-header": inches(twips(model.attr(margin, "header"), TWIPS_PER_INCH / 2, 0, height / 2)),
    "--taoffice-word-footer": inches(twips(model.attr(margin, "footer"), TWIPS_PER_INCH / 2, 0, height / 2)),
  };
}

function wordCssAlignment(value) {
  if (value === "both" || value === "distribute") return "justify";
  return ["center", "left", "right", "start", "end"].includes(value) ? value : undefined;
}

export function wordParagraphStyle(block, formatting, edits, alignment) {
  const { index, align } = block;
  const line = edits.get(spacingKey(index)) ?? formatting[index]?.line;
  const indent = edits.get(indentKey(index)) ?? formatting[index]?.indent;
  const textAlign = wordCssAlignment(edits.get(alignmentKey(index)) ?? alignment) ?? align;
  return { textAlign, lineHeight: line ? Number(line) / 240 : undefined,
    marginInlineStart: indent ? Number(indent) / TWIPS_PER_INCH + "in" : undefined };
}
