import { readFileSync } from "node:fs";
import { strFromU8, strToU8, unzipSync, zipSync } from "fflate";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { openDocx, saveDocxCopy } from "./docxPackage.js";
import { wordPageLayout } from "./wordPageLayout.js";
import { applyWordPageMap } from "./wordPagedLayout.js";
import { renderWordPreview } from "./wordPreview.js";

const fixture = readFileSync("qa-ui-auto-tests/fixtures/taoffice/planning-parity.docx");
const pageSelector = "section.taoffice-word-page";
const headings = ["Section A scope", "Section B work", "Section C review", "Section D release"];
const numberedFooters = ["v", null, "9", "10", null, "VIII"];

beforeAll(() => {
  // jsdom does not measure VML fallback content rendered as SVG.
  Object.defineProperty(SVGElement.prototype, "getBBox", {
    configurable: true, value: () => ({ x: 0, y: 0, width: 0, height: 0 }),
  });
});

afterAll(() => { delete SVGElement.prototype.getBBox; });

async function readPages(bytes) {
  const markup = await renderWordPreview(openDocx(bytes));
  await new Promise((resolve) => requestAnimationFrame(resolve));
  const html = new DOMParser().parseFromString(markup, "text/html");
  return [...html.querySelectorAll(pageSelector)];
}

function measuredMap(layout) {
  return {
    order: layout.pages.flat().map(({ kind, text }) => ({ kind, text })),
    pages: layout.sections.map((section, index) => ({ section, parityFiller: layout.parityFillers.has(index) })),
    blocks: layout.pages.flatMap((blocks, page) => blocks.map(({ order }) => ({
      index: order, page, rect: { x: 10, y: 10, width: 500, height: 30 },
    }))),
  };
}

describe("Word odd and even section starts", () => {
  it("keeps parity pages blank with the preceding paper and places each section at its physical page", async () => {
    const pages = await readPages(fixture);
    expect(pages.map((page) => page.querySelector("article > p")?.textContent ?? "")).toEqual([
      headings[0], "", headings[1], headings[2], "", headings[3],
    ]);
    for (const index of [1, 4]) {
      const blank = pages[index];
      expect(blank.dataset.parityBlank).toBe("true");
      expect(blank.childNodes).toHaveLength(0);
      expect(blank.style.width).toBe(pages[index - 1].style.width);
      expect(blank.style.minHeight).toBe(pages[index - 1].style.minHeight);
    }
    expect(pages[0].querySelector("header")?.textContent).toContain("A planning header");
    expect(pages[3].querySelector("header")?.textContent).toContain("C planning header on even pages");
    expect(pages[3].querySelector("footer")?.textContent).toContain("C planning footer on even pages");
    expect(pages[5].querySelector("header")?.textContent).toContain("D planning header on the first page");
    expect(pages[5].querySelector("footer")?.textContent).toContain("D planning footer on the first page");
    expect(pages.some((page) => page.querySelector('[class*="taoffice-word-section-marker-"]'))).toBe(false);
  });

  it("recalculates simple and complex PAGE and NUMPAGES results in the selected footer", async () => {
    const pages = await readPages(fixture);
    for (const [index, expected] of numberedFooters.entries()) {
      const footer = pages[index].querySelector("footer");
      if (expected) {
        expect(footer?.textContent).toContain("Section page " + expected + " of 6");
        expect(footer?.textContent).not.toMatch(/111|222|TAOMNI_PAGE_FIELD/u);
      } else {
        expect(footer).toBeNull();
      }
    }
  });

  it("selects the previous paper for a parity blank based on the running page number", async () => {
    const parts = unzipSync(fixture);
    const name = "word/document.xml";
    parts[name] = strToU8(strFromU8(parts[name]).replace('w:fmt="lowerRoman" w:start="5"', 'w:fmt="lowerRoman" w:start="6"'));
    const bytes = zipSync(parts);
    const pages = await readPages(bytes);
    expect(pages.map((page) => page.querySelector("article > p")?.textContent ?? "")).toEqual([
      headings[0], headings[1], headings[2], "", headings[3],
    ]);
    expect(pages[0].querySelector("header, footer")).toBeNull();
    expect(pages[1].textContent).toContain("Section page 9 of 5");
    const layout = wordPageLayout(openDocx(bytes));
    expect([...layout.parityFillers]).toEqual([3]);
    expect(layout.pageNumbers.map(({ number }) => number)).toEqual([6, 9, 10, 11, 8]);
  });

  it("counts explicitly broken pages before the next odd section", async () => {
    const parts = unzipSync(fixture);
    const name = "word/document.xml";
    parts[name] = strToU8(strFromU8(parts[name]).replace("Scope and assumptions.",
      'Scope and assumptions.</w:t><w:br w:type="page"/><w:t>Scope addendum.'));
    const pages = await readPages(zipSync(parts));
    expect(pages).toHaveLength(6);
    expect(pages[1].textContent).toContain("Scope addendum.");
    expect(pages[1].dataset.parityBlank).toBeUndefined();
    expect(pages[1].querySelector("header, footer")).toBeNull();
    expect(pages[2].textContent).toContain(headings[1]);
    expect(pages[4].childNodes).toHaveLength(0);
    expect(pages[5].textContent).toContain(headings[3]);
  });

  it("inherits first-page and even-page relationships independently", async () => {
    const parts = unzipSync(fixture);
    const name = "word/document.xml";
    const source = strFromU8(parts[name]);
    const finalSection = source.lastIndexOf("<w:sectPr");
    const inheritedFirst = source.slice(finalSection).match(/<w:headerReference w:type="first"[^>]*\/>/u)[0];
    const withOnlyInheritedFirst = source.slice(0, finalSection)
      .replace("<w:sectPr>", "<w:sectPr>" + inheritedFirst)
      + source.slice(finalSection).replace(inheritedFirst, "");
    parts[name] = strToU8(withOnlyInheritedFirst);
    const pages = await readPages(zipSync(parts));
    expect(pages[0].querySelector("header")?.textContent).toContain("A planning header");
    expect(pages[3].querySelector("header")?.textContent).toContain("C planning header on even pages");
    expect(pages[5].querySelector("header")?.textContent).toContain("D planning header on the first page");
  });

  it("projects only actual content and header text boxes onto editable pages", () => {
    const document = openDocx(fixture);
    const layout = wordPageLayout(document);
    expect(layout.pages.map((page) => page[0]?.text ?? "")).toEqual([
      headings[0], "", headings[1], headings[2], "", headings[3],
    ]);
    expect(layout.sections).toEqual([0, 0, 1, 2, 2, 3]);
    expect([...layout.parityFillers]).toEqual([1, 4]);
    expect(layout.pageNumbers.map(({ number }) => number)).toEqual([5, 6, 9, 10, 11, 8]);
    expect(layout.decorations[2].footer[0].runs.filter(({ field }) => field).map(({ field }) => field.name))
      .toEqual(["PAGE", "NUMPAGES"]);
    expect(layout.textBoxes.map((page) => page.map((box) => box.paragraphs[0].text))).toEqual([
      ["A planning note"], [], [], ["C planning note"], [], [],
    ]);

    const result = measuredMap(layout);
    const measured = applyWordPageMap(document, layout, result, new Map());
    expect(measured).toMatchObject({ measured: true, sections: layout.sections, pages: layout.pages,
      parityFillers: layout.parityFillers, textBoxes: layout.textBoxes, pageNumbers: layout.pageNumbers });
    result.blocks.find((block) => block.page === 2).page = 1;
    expect(applyWordPageMap(document, layout, result, new Map())).toBeNull();
  });

  it("preserves section starts and related package parts across an edit and reopen", async () => {
    const document = openDocx(fixture);
    const paragraph = document.paragraphs.find(({ text }) => text === "Work and schedule.");
    const text = "Work and updated schedule.";
    const output = saveDocxCopy(document, new Map([[paragraph.id, text]]));
    const reopened = openDocx(output);
    expect(reopened.paragraphs.find(item => item.id === paragraph.id).text).toBe(text);
    expect(wordPageLayout(reopened).sections).toEqual(wordPageLayout(document).sections);
    for (const [name, bytes] of Object.entries(document.parts)) {
      if (name !== "word/document.xml") expect(Buffer.from(reopened.parts[name]).equals(bytes), name).toBe(true);
    }
    const pages = await readPages(output);
    expect(pages[2].textContent).toContain(text);
    expect(pages[2].querySelector("footer")?.textContent).toContain("Section page 9 of 6");
    expect(pages[1].childNodes).toHaveLength(0);
    expect(pages[4].childNodes).toHaveLength(0);
  });
});
