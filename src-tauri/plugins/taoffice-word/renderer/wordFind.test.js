import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { openDocx, saveDocxCopy } from "./docxPackage.js";
import { findWordText, replaceWordMatches, wordEditingSearchBlocks } from "./wordFindText.js";
import { highlightWordPreview, wordPreviewSearchBlocks } from "./wordFindPreview.js";
import { wordPageLayout } from "./wordPageLayout.js";

describe("Word Find", () => {
  it("finds literal text across mixed runs without changing the preview structure", () => {
    const preview = document.implementation.createHTMLDocument();
    preview.body.innerHTML = '<section class="taoffice-word-page"><header><p>OK (x)</p></header>'
      + '<article><p><em>审查 (</em><strong>X)</strong></p><p>审查 (x)</p></article></section>';
    const original = preview.body.innerHTML;
    const blocks = wordPreviewSearchBlocks(preview);
    const result = findWordText(blocks, "(x)");
    expect(result.matches.map(({ start, end }) => [start, end])).toEqual([[3, 6], [3, 6]]);
    const shown = highlightWordPreview(result.matches);
    expect([...shown.marks.values()].map((parts) => parts.map((mark) => mark.textContent))).toEqual([["(", "X)"], ["(x)"]]);
    expect(preview.querySelector("strong > mark").textContent).toBe("X)");
    shown.clear();
    expect(preview.body.innerHTML).toBe(original);
  });

  it("finds and highlights a phrase across pages of the same paragraph", () => {
    const preview = document.implementation.createHTMLDocument();
    preview.body.innerHTML = '<section class="taoffice-word-page"><article>'
      + '<p data-word-flow-paragraph="5"><span>delivery </span></p></article></section>'
      + '<section class="taoffice-word-page"><article>'
      + '<p data-word-flow-paragraph="5"><strong>schedule</strong> pending</p>'
      + '<p>delivery</p><p> schedule</p></article></section>';
    const blocks = wordPreviewSearchBlocks(preview);
    const results = findWordText(blocks, "delivery schedule");
    expect(results.matches).toHaveLength(1);
    const highlighted = highlightWordPreview(results.matches);
    expect([...highlighted.marks.get(0)].map((mark) => mark.textContent)).toEqual(["delivery ", "schedule"]);
    highlighted.clear();
    expect(findWordText(wordPreviewSearchBlocks(preview), "delivery schedule").matches).toHaveLength(1);
  });

  it("preserves non-target parts and writes all supported matches through one draft update", () => {
    const source = openDocx(new Uint8Array(readFileSync("qa-ui-auto-tests/fixtures/taoffice/planning-notes.docx")));
    const edits = new Map([[5, "assigned owner"]]);
    const blocks = wordEditingSearchBlocks(wordPageLayout(source).pages, edits);
    const { matches } = findWordText(blocks, "owner");
    expect(matches).toHaveLength(3);
    const result = replaceWordMatches(matches, "reviewer", edits);
    expect(result.replaced).toBe(3);
    expect(edits).toEqual(new Map([[5, "assigned owner"]]));
    const reopened = openDocx(saveDocxCopy(source, result.edits));
    expect(reopened.paragraphs[1].text).toBe("Baseline plan & reviewers");
    expect(reopened.paragraphs[2].text).toBe("reviewer approval is required.");
    expect(reopened.paragraphs[5].text).toBe("assigned reviewer");
    for (const part of Object.keys(source.parts).filter((name) => name !== "word/document.xml")) {
      expect(reopened.parts[part]).toEqual(source.parts[part]);
    }
  });

  it("skips read-only paragraphs and rejects an overlong batch before returning edits", () => {
    const blocks = [
      { anchor: {}, text: "word", paragraph: { id: 1, text: "word" } },
      { anchor: {}, text: "word word", paragraph: { id: 2, text: "word word" } },
      { anchor: {}, text: "word", paragraph: { id: 3, text: "word", revisions: true } },
    ];
    const { matches } = findWordText(blocks, "word");
    const edits = new Map([[5, "Another change"]]);
    const result = replaceWordMatches(matches, "", edits);
    expect(result.replaced).toBe(3);
    expect(result.edits.has(3)).toBe(false);
    expect(replaceWordMatches(matches, "长".repeat(3000), edits)).toBeNull();
    expect(edits).toEqual(new Map([[5, "Another change"]]));
    expect(findWordText([{ anchor: {}, text: "x".repeat(2001) }], "x")).toMatchObject({ truncated: true });
  });
});
