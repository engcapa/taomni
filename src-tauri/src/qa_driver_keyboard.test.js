import { readFileSync } from "node:fs";
import { afterEach, describe, expect, it, vi } from "vitest";

const source = readFileSync("src-tauri/src/qa_driver_keyboard.js", "utf8");
const moveSelection = new Function(source + "\nreturn moveQaEditableSelection;")();

function field() {
  const editor = document.createElement("div");
  editor.innerHTML = "<span>Owner</span><span> approval is required.</span>";
  document.body.append(editor);
  Object.defineProperty(editor, "isContentEditable", { value: true });
  return editor;
}

afterEach(() => {
  document.getSelection().removeAllRanges();
  document.body.replaceChildren();
});

describe("WKWebView QA contenteditable keyboard defaults", () => {
  it("moves in the active line and extends a character selection across formats", () => {
    const editor = field();
    const range = document.getSelection();
    range.collapse(editor.firstChild.firstChild, 3);
    range.modify = vi.fn();
    expect(moveSelection(editor, "ArrowLeft", { Meta: true })).toBe(true);
    expect(range.modify).toHaveBeenCalledWith("move", "backward", "lineboundary");
    expect(moveSelection(editor, "ArrowRight", { Shift: true })).toBe(true);
    expect(range.modify).toHaveBeenLastCalledWith("extend", "right", "character");
    delete range.modify;
  });

  it("keeps document-boundary shortcuts scoped to the active editor", () => {
    const editor = field();
    const range = document.getSelection();
    range.collapse(editor.firstChild.firstChild, 3);
    expect(moveSelection(editor, "End", { Meta: true, Shift: true })).toBe(true);
    expect(range.toString()).toBe("er approval is required.");
    expect(moveSelection(editor, "Home", { Meta: true })).toBe(true);
    expect(range.anchorNode).toBe(editor);
    expect(range.anchorOffset).toBe(0);
    range.collapse(document.body, 0);
    expect(moveSelection(editor, "ArrowRight", {})).toBe(false);
  });
});
