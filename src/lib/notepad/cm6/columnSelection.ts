import { type Extension } from "@codemirror/state";
import { type EditorView } from "@codemirror/view";
import {
  buildRectangularSelection,
  createColumnSelectionExtensions,
} from "../../editor/columnSelection";
import { formatColumnCell, type ColumnInsertSpec } from "../transforms/column";

export { buildRectangularSelection };

export function createColumnSelectionExtension(): Extension {
  return createColumnSelectionExtensions({ includeKeyboard: true });
}

/**
 * Insert text or incremental number sequence across all rectangular ranges (or from active line).
 */
export function applyColumnEditorToView(view: EditorView, spec: ColumnInsertSpec): boolean {
  if (view.state.readOnly) return false;
  const { doc, selection } = view.state;
  const ranges = selection.ranges;
  if (ranges.length > 1) {
    const changes = ranges.map((range, idx) => ({
      from: range.from,
      to: range.to,
      insert: formatColumnCell(spec, idx, ranges.length),
    }));
    view.dispatch({ changes });
    return true;
  }

  const main = selection.main;
  const startLine = doc.lineAt(main.from);
  let endLineNum = doc.lineAt(main.to).number;
  if (main.to > main.from && doc.lineAt(main.to).from === main.to && endLineNum > startLine.number) {
    endLineNum -= 1;
  }
  const col = main.from - startLine.from;
  const totalRows = endLineNum - startLine.number + 1;
  const changes = [];
  for (let ln = startLine.number; ln <= endLineNum; ln += 1) {
    const line = doc.line(ln);
    const cell = formatColumnCell(spec, ln - startLine.number, totalRows);
    const pad = line.length < col ? " ".repeat(col - line.length) : "";
    const pos = Math.min(line.to, line.from + col);
    changes.push({ from: pos, to: pos, insert: pad + cell });
  }
  view.dispatch({ changes });
  return true;
}

/** Paste rectangular clipboard text line-by-line across column ranges when shapes match. */
export function applyColumnPasteToView(view: EditorView, clipText: string): boolean {
  if (view.state.readOnly) return false;
  const clipLines = clipText.replace(/\r\n/g, "\n").split("\n");
  const { doc, selection } = view.state;
  if (selection.ranges.length > 1) {
    const changes = selection.ranges.map((r, i) => ({
      from: r.from,
      to: r.to,
      insert: clipLines[i % clipLines.length] ?? "",
    }));
    view.dispatch({ changes });
    return true;
  }

  const startLine = doc.lineAt(selection.main.from);
  const col = selection.main.from - startLine.from;
  const changes = [];
  for (let i = 0; i < clipLines.length; i += 1) {
    const targetLn = startLine.number + i;
    if (targetLn <= doc.lines) {
      const line = doc.line(targetLn);
      const pad = line.length < col ? " ".repeat(col - line.length) : "";
      const pos = Math.min(line.to, line.from + col);
      changes.push({ from: pos, to: pos, insert: pad + clipLines[i] });
    }
  }
  if (changes.length > 0) view.dispatch({ changes });
  return true;
}
