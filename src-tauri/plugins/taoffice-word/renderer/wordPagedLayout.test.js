import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { openDocx } from "./docxPackage.js";
import { wordPageLayout } from "./wordPageLayout.js";
import { applyWordPageMap } from "./wordPagedLayout.js";

const rect = { x: 10, y: 10, width: 500, height: 30 };

function fixture() {
  const document = openDocx(readFileSync("qa-ui-auto-tests/fixtures/taoffice/planning-pagination.docx"));
  const layout = wordPageLayout(document);
  const blocks = layout.pages.flat();
  const last = layout.pages[0].at(-1).order;
  const result = {
    order: blocks.map((block) => ({ kind: block.kind, text: block.text })),
    pages: [{ section: 0 }, { section: 0 }, { section: 1 }],
    blocks: blocks.map(({ order }) => ({
      page: order <= 5 ? 0 : order <= last ? 1 : 2, index: order, rect,
    })),
  };
  return { document, layout, result };
}

describe("Word pagination projection", () => {
  it("keeps section order and handles compatible blocks moved to an additional page", () => {
    const { document, layout, result } = fixture();
    expect(layout.pages).toHaveLength(2);
    const paged = applyWordPageMap(document, layout, result, new Map());
    expect(paged.measured).toBe(true);
    expect(paged.sections).toEqual([0, 0, 1]);
    expect(paged.pages.flat()).toEqual(layout.pages.flat());
    expect(paged.pages[2][0].text).toBe("第二节 · 交付与验收");
  });

  it("refuses a stale page map or reordering that would target the wrong selection", () => {
    const { document, layout, result } = fixture();
    expect(applyWordPageMap(document, layout, result, new Map([[0, "另一份合同"]]))).toBeNull();
    result.blocks[0] = { ...result.blocks[0], page: 1 };
    expect(applyWordPageMap(document, layout, result, new Map())).toBeNull();
  });

  it("ignores the measurement paragraph after a final table on its existing page", () => {
    const document = openDocx(readFileSync("qa-ui-auto-tests/fixtures/taoffice/planning-sections.docx"));
    const layout = wordPageLayout(document);
    const order = layout.pages[0].map((block) => ({ kind: block.kind, text: block.text }));
    order.push({ kind: "paragraph", text: "" });
    const result = {
      order, pages: [{ section: 0 }],
      blocks: order.map((_, index) => ({ index, page: 0, rect })),
    };
    expect(applyWordPageMap(document, layout, result, new Map())?.pages).toEqual(layout.pages);
    result.pages.push({ section: 1 });
    result.blocks.at(-1).page = 1;
    expect(applyWordPageMap(document, layout, result, new Map())).toBeNull();
  });
});
