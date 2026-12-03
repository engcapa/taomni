import { afterEach, describe, expect, it } from "vitest";
import { renderWordParagraph, wordParagraphPaste } from "./wordParagraphDom.js";
import { setWordParagraphSelection, wordDocumentSelection, wordParagraphSelection } from "./wordParagraphSelection.js";
import { MAX_PARAGRAPH_LENGTH } from "./wordXml.js";

afterEach(() => {
  document.body.replaceChildren();
  document.getSelection().removeAllRanges();
});

describe("Word paragraph rendering and selection", () => {
  it("paints real text exactly once using each run's format, with search marks crossing runs", () => {
    const editor = document.createElement("div");
    document.body.append(editor);
    renderWordParagraph(editor, "Owner批准", [
      { text: "Owner", marks: { bold: true, underline: true, strike: true, color: "#D9363E", fontSizePt: 18, fontFamily: "Times New Roman" } },
      { text: "批准", marks: { fontSizePt: 11, fontFamily: "SimSun" } },
    ], [{ index: 0, start: 3, end: 6 }], 0);
    const [first, second] = editor.children;
    expect(editor.textContent).toBe("Owner批准");
    expect(first.style.fontSize).toBe("18pt");
    expect(first.style.textDecoration).toBe("underline line-through");
    expect(first.style.color).toBe("rgb(217, 54, 62)");
    expect(second.style.fontSize).toBe("11pt");
    expect(second.style.textDecoration).toBe("none");
    expect(first.style.fontFamily).toContain("Times New Roman");
    expect(second.style.fontFamily).toContain("SimSun");
    expect(Array.from(editor.querySelectorAll("[data-word-find-current]"), (node) => node.textContent)).toEqual(["er", "批"]);
  });

  it("restores a backward UTF-16 range across run and search-highlight boundaries", () => {
    const editor = document.createElement("div");
    document.body.append(editor);
    const runs = [{ text: "A😀", marks: { bold: true } }, { text: "中文B", marks: {} }];
    renderWordParagraph(editor, "A😀中文B", runs, [{ index: 2, start: 1, end: 4 }], 2);
    setWordParagraphSelection(editor, 1, 5, "backward");
    const selection = wordParagraphSelection(editor);
    expect(selection).toEqual({ start: 1, end: 5, direction: "backward" });
    expect(document.getSelection().toString()).toBe("😀中文");
    renderWordParagraph(editor, "A😀中文B", runs);
    setWordParagraphSelection(editor, selection.start, selection.end, selection.direction);
    expect(wordParagraphSelection(editor)).toEqual(selection);
    document.getSelection().collapse(document.body, 0);
    expect(wordParagraphSelection(editor)).toBeNull();
  });

  it("provides a caret target for empty paragraphs and truncates pasted text on a code-point boundary", () => {
    const editor = document.createElement("div");
    document.body.append(editor);
    renderWordParagraph(editor, "", []);
    setWordParagraphSelection(editor, 0);
    expect(editor.firstChild.tagName).toBe("BR");
    expect(wordParagraphSelection(editor)).toMatchObject({ start: 0, end: 0 });
    expect(wordParagraphPaste("abcd", { start: 1, end: 3 }, "批\r\n准\t事项\n"))
      .toEqual({ next: "a批 准 事项d", caret: 7 });
    const full = "A".repeat(MAX_PARAGRAPH_LENGTH - 1);
    expect(wordParagraphPaste(full, { start: 1, end: 1 }, "😀X"))
      .toEqual({ next: full, caret: 1 });
  });

  it("orders native endpoints across paragraph fields", () => {
    const surface = document.createElement("div");
    surface.innerHTML = '<div contenteditable="true" data-word-paragraph="0">Alpha</div><div contenteditable="true" data-word-paragraph="1">Beta</div>';
    document.body.append(surface);
    const first = surface.children[0].firstChild;
    const second = surface.children[1].firstChild;
    document.getSelection().setBaseAndExtent(first, 2, second, 2);
    expect(wordDocumentSelection(surface)).toMatchObject({
      index: 0, endIndex: 1, start: 2, end: 2,
    });
    document.getSelection().setBaseAndExtent(second, 2, first, 2);
    expect(wordDocumentSelection(surface)).toEqual({ index: 0, endIndex: 1, start: 2, end: 2 });
  });
});
