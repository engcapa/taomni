import { EditorSelection, EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { describe, expect, it, vi } from "vitest";
import {
  buildRectangularSelection,
  collectSelectedText,
  createColumnSelectionExtensions,
  cutSelectionRanges,
  isColumnSelectionMouseEvent,
  selectionSummary,
} from "./columnSelection";

function makeEditor(doc: string, options: {
  selection?: EditorSelection;
  isColumnModeActive?: () => boolean;
  includeKeyboard?: boolean;
} = {}) {
  const view = new EditorView({
    parent: document.body,
    state: EditorState.create({
      doc,
      selection: options.selection,
      extensions: [
        EditorState.allowMultipleSelections.of(true),
        ...createColumnSelectionExtensions({
          isColumnModeActive: options.isColumnModeActive,
          includeKeyboard: options.includeKeyboard,
        }),
      ],
    }),
  });
  return view;
}

describe("columnSelection shared CodeMirror helpers", () => {
  it("matches Alt drag, Ctrl+Shift drag, and active column mode only on primary button", () => {
    expect(isColumnSelectionMouseEvent({ button: 0, altKey: true, ctrlKey: false, shiftKey: false })).toBe(true);
    expect(isColumnSelectionMouseEvent({ button: 0, altKey: false, ctrlKey: true, shiftKey: true })).toBe(true);
    expect(isColumnSelectionMouseEvent({ button: 0, altKey: false, ctrlKey: true, shiftKey: false })).toBe(false);
    expect(isColumnSelectionMouseEvent({ button: 0, altKey: false, ctrlKey: false, shiftKey: false }, true)).toBe(true);
    expect(isColumnSelectionMouseEvent({ button: 1, altKey: true, ctrlKey: true, shiftKey: true }, true)).toBe(false);
  });

  it("collects, summarizes, and atomically cuts all non-empty rectangular ranges", () => {
    const doc = "abcd\nefgh\nijkl";
    const view = makeEditor(doc);
    try {
      const rect = buildRectangularSelection(view.state.doc, 1, 1, 3, 3);
      view.dispatch({ selection: rect });

      expect(collectSelectedText(view.state)).toBe("bc\nfg\njk");
      expect(selectionSummary(view.state)).toEqual({ selChars: 6, selLines: 3 });

      expect(cutSelectionRanges(view)).toBe(true);
      expect(view.state.doc.toString()).toBe("ad\neh\nil");
      expect(collectSelectedText(view.state)).toBeNull();
      expect(selectionSummary(view.state)).toEqual({ selChars: 0, selLines: 0 });
      expect(cutSelectionRanges(view)).toBe(false);
    } finally {
      view.destroy();
    }
  });

  it("does not merge pre-existing selection into a Ctrl+Shift drag via clickAddsSelectionRange", () => {
    const view = makeEditor("alpha\nbravo\ncharlie", {
      selection: EditorSelection.create([EditorSelection.range(0, 5)]),
    });
    const coords = vi.spyOn(view, "posAtCoords").mockImplementation(({ y }) => {
      if (y < 20) return 1; // line 1, col 1
      return 7; // line 2, col 1
    });
    const coordsAtPos = vi.spyOn(view, "coordsAtPos").mockReturnValue({
      left: 0,
      right: 8,
      top: 0,
      bottom: 16,
    });
    try {
      view.contentDOM.dispatchEvent(new MouseEvent("mousedown", {
        button: 0,
        buttons: 1,
        ctrlKey: true,
        shiftKey: true,
        clientX: 10,
        clientY: 10,
        bubbles: true,
        cancelable: true,
      }));
      // Pre-existing selection covering clicked offset must collapse so MouseSelection
      // starts a clean rectangle rather than drag-moving or concatenating startSel.
      expect(view.state.selection.ranges).toHaveLength(1);
      expect(view.state.selection.main.empty).toBe(true);
      expect(view.state.selection.main.from).toBe(1);

      document.dispatchEvent(new MouseEvent("mousemove", {
        button: 0,
        buttons: 1,
        ctrlKey: true,
        shiftKey: true,
        clientX: 10,
        clientY: 30,
        bubbles: true,
      }));
      document.dispatchEvent(new MouseEvent("mouseup", {
        button: 0,
        buttons: 0,
        ctrlKey: true,
        shiftKey: true,
        clientX: 10,
        clientY: 30,
        bubbles: true,
      }));

      // Two lines selected at col 1, NOT merged with the old [0, 5] range.
      expect(view.state.selection.ranges.map((r) => [r.from, r.to])).toEqual([
        [1, 1],
        [7, 7],
      ]);
    } finally {
      coords.mockRestore();
      coordsAtPos.mockRestore();
      view.destroy();
    }
  });

  it("toggles the Ctrl+Shift crosshair class and clears it on window blur and destroy", () => {
    const view = makeEditor("one\ntwo");
    try {
      view.contentDOM.dispatchEvent(new KeyboardEvent("keydown", {
        key: "Shift",
        ctrlKey: true,
        shiftKey: true,
        bubbles: true,
      }));
      expect(view.dom).toHaveClass("cm-column-selection-crosshair");

      view.contentDOM.dispatchEvent(new KeyboardEvent("keydown", {
        key: "Meta",
        ctrlKey: true,
        shiftKey: true,
        metaKey: true,
        bubbles: true,
      }));
      expect(view.dom).not.toHaveClass("cm-column-selection-crosshair");

      view.contentDOM.dispatchEvent(new MouseEvent("mousemove", {
        ctrlKey: true,
        shiftKey: true,
        bubbles: true,
      }));
      expect(view.dom).toHaveClass("cm-column-selection-crosshair");

      window.dispatchEvent(new Event("blur"));
      expect(view.dom).not.toHaveClass("cm-column-selection-crosshair");
    } finally {
      view.destroy();
    }
    expect(view.dom).not.toHaveClass("cm-column-selection-crosshair");
  });

  it("yields virtualSpaceClickHandler mousedown events when column selection modifiers or column mode are active", async () => {
    const { virtualSpaceClickHandler } = await import("../../components/editor/workspace/virtualSpace/input");
    const { editorVirtualSpacePolicy } = await import("../../components/editor/workspace/virtualSpace/policy");
    const { virtualSpaceOverflowField } = await import("../../components/editor/workspace/virtualSpace/overflow");
    const host = document.createElement("div");
    document.body.appendChild(host);
    const view = new EditorView({
      parent: host,
      state: EditorState.create({
        doc: "short\nline",
        extensions: [
          virtualSpaceOverflowField,
          editorVirtualSpacePolicy.of({ afterLineEnd: true, atFileBottom: true }),
          virtualSpaceClickHandler,
        ],
      }),
    });
    const posAtCoords = vi.spyOn(view, "posAtCoords").mockReturnValue(5);
    const coordsAtPos = vi.spyOn(view, "coordsAtPos").mockReturnValue({ left: 40, right: 40, top: 0, bottom: 16 });
    try {
      for (const mods of [{ altKey: true }, { ctrlKey: true, shiftKey: true }]) {
        const event = new MouseEvent("mousedown", { bubbles: true, cancelable: true, button: 0, clientX: 90, clientY: 8, ...mods });
        view.contentDOM.dispatchEvent(event);
        expect(view.state.field(virtualSpaceOverflowField).size).toBe(0);
      }
      host.setAttribute("data-column-selection", "true");
      view.contentDOM.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, cancelable: true, button: 0, clientX: 90, clientY: 8 }));
      expect(view.state.field(virtualSpaceOverflowField).size).toBe(0);
    } finally {
      posAtCoords.mockRestore();
      coordsAtPos.mockRestore();
      view.destroy();
      host.remove();
    }
  });
});
