import { EditorSelection, Prec, type EditorState, type Extension, type Text } from "@codemirror/state";
import { crosshairCursor, EditorView, keymap, rectangularSelection, ViewPlugin } from "@codemirror/view";
import { getAppPlatform } from "../runtime";

const CTRL_SHIFT_CROSSHAIR_CLASS = "cm-column-selection-crosshair";

const ctrlShiftCrosshairTheme = EditorView.theme({
  [`&.${CTRL_SHIFT_CROSSHAIR_CLASS}, &.${CTRL_SHIFT_CROSSHAIR_CLASS} .cm-content, &.${CTRL_SHIFT_CROSSHAIR_CLASS} .cm-line`]: {
    cursor: "crosshair !important",
  },
});

/** Shared mouse predicate for column/rectangular selection across editors. */
export function isColumnSelectionMouseEvent(
  event: Pick<MouseEvent, "button" | "altKey" | "ctrlKey" | "shiftKey">,
  columnModeActive = false,
): boolean {
  return event.button === 0 && (columnModeActive || event.altKey || (event.ctrlKey && event.shiftKey));
}

export function buildRectangularSelection(
  doc: Text,
  anchorLineIdx: number,
  anchorCol: number,
  headLineIdx: number,
  headCol: number,
): EditorSelection {
  const startLine = Math.max(1, Math.min(anchorLineIdx, headLineIdx));
  const endLine = Math.min(doc.lines, Math.max(anchorLineIdx, headLineIdx));
  const minCol = Math.max(0, Math.min(anchorCol, headCol));
  const maxCol = Math.max(0, Math.max(anchorCol, headCol));

  const ranges = [];
  for (let ln = startLine; ln <= endLine; ln += 1) {
    const line = doc.line(ln);
    const from = Math.min(line.to, line.from + minCol);
    const to = Math.min(line.to, line.from + maxCol);
    ranges.push(EditorSelection.range(from, to));
  }
  return EditorSelection.create(ranges, headLineIdx >= anchorLineIdx ? ranges.length - 1 : 0);
}

function stepColumnSelection(view: EditorView, dLine: number, dCol: number): boolean {
  const { doc, selection } = view.state;
  const ranges = selection.ranges;
  const first = ranges[0];
  const last = ranges[ranges.length - 1];
  const primary = selection.main;
  const headAtBottom = primary === last && (ranges.length === 1 || primary.head >= first.head);

  const anchorRange = headAtBottom ? first : last;
  const anchorLine = doc.lineAt(anchorRange.anchor).number;
  const anchorCol = anchorRange.anchor - doc.line(anchorLine).from;

  const headLine = doc.lineAt(primary.head).number;
  const headCol = primary.head - doc.line(headLine).from;

  const nextHeadLine = Math.max(1, Math.min(doc.lines, headLine + dLine));
  const nextHeadCol = Math.max(0, headCol + dCol);

  view.dispatch({
    selection: buildRectangularSelection(doc, anchorLine, anchorCol, nextHeadLine, nextHeadCol),
    scrollIntoView: true,
  });
  return true;
}

function isCtrlShiftOnlyModifier(event: KeyboardEvent | MouseEvent): boolean {
  return event.ctrlKey && event.shiftKey && !event.altKey && !event.metaKey;
}

function createCtrlShiftCrosshairExtension(): Extension {
  const plugin = ViewPlugin.fromClass(class {
    private active = false;
    private readonly win: Window | null;

    constructor(private readonly view: EditorView) {
      this.win = view.dom.ownerDocument.defaultView;
      this.win?.addEventListener("blur", this.handleBlur);
    }

    set(next: boolean): void {
      if (this.active === next) return;
      this.active = next;
      this.view.dom.classList.toggle(CTRL_SHIFT_CROSSHAIR_CLASS, next);
    }

    private readonly handleBlur = (): void => {
      this.set(false);
    };

    destroy(): void {
      this.win?.removeEventListener("blur", this.handleBlur);
      this.view.dom.classList.remove(CTRL_SHIFT_CROSSHAIR_CLASS);
    }
  }, {
    eventObservers: {
      keydown(event) {
        this.set(isCtrlShiftOnlyModifier(event));
      },
      keyup(event) {
        this.set(isCtrlShiftOnlyModifier(event));
      },
      mousemove(event) {
        this.set(isCtrlShiftOnlyModifier(event));
      },
    },
  });
  return [ctrlShiftCrosshairTheme, plugin];
}

export interface ColumnSelectionOptions {
  isColumnModeActive?: () => boolean;
  includeKeyboard?: boolean;
}

/**
 * Shared CodeMirror column/rectangular selection behavior:
 * - Accepts Alt+drag and Ctrl+Shift+drag (Linux WM-safe) plus optional column mode.
 * - Prevents non-macOS Ctrl+Shift+drag from being treated as clickAddsSelectionRange
 *   (which would merge the pre-existing selection into the rectangle).
 * - Collapses an enclosing selection before MouseSelection starts so dragging
 *   from inside an existing selection begins a fresh rectangle instead of drag-moving text.
 */
export function createColumnSelectionExtensions(options: ColumnSelectionOptions = {}): Extension[] {
  const matches = (event: MouseEvent) => isColumnSelectionMouseEvent(
    event,
    options.isColumnModeActive?.() ?? false,
  );
  const extensions: Extension[] = [
    rectangularSelection({ eventFilter: matches }),
    EditorView.clickAddsSelectionRange.of((event) => {
      if (matches(event)) return false;
      return getAppPlatform() === "macos" ? event.metaKey : event.ctrlKey;
    }),
    Prec.high(EditorView.domEventHandlers({
      mousedown(event, view) {
        if (!matches(event)) return false;
        const { selection } = view.state;
        if (selection.ranges.every((range) => range.empty)) return false;
        const pos = view.posAtCoords({ x: event.clientX, y: event.clientY }, false);
        if (pos === null) return false;
        const insideSelection = selection.ranges.some(
          (range) => !range.empty && pos >= range.from && pos <= range.to,
        );
        if (!insideSelection) return false;
        view.dispatch({ selection: { anchor: pos }, userEvent: "select.pointer" });
        return false;
      },
    })),
    crosshairCursor(),
    createCtrlShiftCrosshairExtension(),
  ];
  if (options.includeKeyboard) {
    extensions.push(keymap.of([
      { key: "Alt-Shift-ArrowDown", run: (v) => stepColumnSelection(v, 1, 0) },
      { key: "Alt-Shift-ArrowUp", run: (v) => stepColumnSelection(v, -1, 0) },
      { key: "Alt-Shift-ArrowRight", run: (v) => stepColumnSelection(v, 0, 1) },
      { key: "Alt-Shift-ArrowLeft", run: (v) => stepColumnSelection(v, 0, -1) },
    ]));
  }
  return extensions;
}

/** Join all non-empty selection ranges using the document line break (matching CM native copy). */
export function collectSelectedText(state: EditorState): string | null {
  const segments: string[] = [];
  for (const range of state.selection.ranges) {
    if (!range.empty) segments.push(state.sliceDoc(range.from, range.to));
  }
  return segments.length > 0 ? segments.join(state.lineBreak) : null;
}

/** Remove all non-empty selection ranges in a single undoable transaction. */
export function cutSelectionRanges(view: EditorView): boolean {
  const ranges = view.state.selection.ranges.filter((range) => !range.empty);
  if (ranges.length === 0) return false;
  view.dispatch({
    changes: ranges.map((range) => ({ from: range.from, to: range.to, insert: "" })),
    scrollIntoView: true,
    userEvent: "delete.cut",
  });
  return true;
}

/** Measure total selected characters and unique spanned lines across all selection ranges. */
export function selectionSummary(state: EditorState): { selChars: number; selLines: number } {
  const nonEmpty = state.selection.ranges.filter((range) => !range.empty);
  if (nonEmpty.length === 0) return { selChars: 0, selLines: 0 };
  let selChars = 0;
  const lines = new Set<number>();
  for (const range of nonEmpty) {
    selChars += Math.abs(range.to - range.from);
    const fromLine = state.doc.lineAt(range.from).number;
    const toLine = state.doc.lineAt(range.to).number;
    for (let ln = fromLine; ln <= toLine; ln += 1) lines.add(ln);
  }
  return { selChars, selLines: lines.size };
}
