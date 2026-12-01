import { columnName, COLUMNS, moveInSheet, ROWS } from "./workbook.js";
import { a1Cell } from "./workbookSortReferences.js";
import { cycleFormulaReference, formulaPointSlot, pointReference, replaceFormulaReference } from "./workbookFormulaPoint.js";

const { React } = globalThis.__taomniHost;
const arrows = ["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"];

export function useWorkbookFormulaPoint({ draft, setDraft, active, pending, range, cursor, grid, sheetName, platform, onBrowseSheet }) {
  const field = React.useRef(null);
  const gesture = React.useRef(null);
  const composing = React.useRef(false);
  const appliedCaret = React.useRef(null);
  const enabled = active && draft?.type === "input";

  React.useLayoutEffect(() => {
    if (enabled && draft.caret && draft.caret !== appliedCaret.current && field.current) {
      appliedCaret.current = draft.caret;
      field.current.focus({ preventScroll: true });
      field.current.setSelectionRange(draft.caret.start, draft.caret.end);
    }
    if (!enabled) {
      gesture.current = null;
      composing.current = false;
    }
  }, [draft?.caret, enabled]);

  function slot() {
    const input = field.current;
    if (!enabled || draft.editCaret || composing.current || !input || input.readOnly) return null;
    return formulaPointSlot(input.value, input.selectionStart, input.selectionEnd, draft.reference);
  }

  function update(result, reference = null) {
    setDraft({ ...draft, value: result.value,
      reference: reference && { ...reference, start: result.start, end: result.end },
      caret: { start: result.end, end: result.end },
    });
  }

  function pick(selection, first, last) {
    const name = range.sheet === draft.sheet ? null : sheetName;
    const result = replaceFormulaReference(selection.value, selection.slot, pointReference(first, last, name));
    if (result.value.length <= field.current.maxLength) update(result, { sheet: range.sheet, first, last });
  }

  function cycle() {
    const input = field.current;
    if (!enabled || composing.current || !input || input.readOnly) return false;
    const result = cycleFormulaReference(input.value, input.selectionStart, input.selectionEnd);
    if (!result || result.value.length > input.maxLength) return false;
    const selected = draft.reference?.start === result.start ? draft.reference : null;
    update(result, selected);
    return true;
  }

  function beforeSwitch() {
    return Boolean(slot());
  }

  function switchSheet() {
    if (!beforeSwitch()) return;
    const input = field.current;
    setDraft({ ...draft, place: "formula", browsingSheets: true, caret: { start: input.selectionStart, end: input.selectionEnd } });
  }

  function keepDraft(target) {
    if (gesture.current) return true;
    if (target?.dataset?.testid === "taoffice-excel-sheet") return beforeSwitch();
    return enabled && target?.dataset?.testid === "taoffice-excel-reference-toggle";
  }

  function onKeyDown(event) {
    const unmodified = !event.altKey && !event.metaKey && !event.ctrlKey;
    const macCycle = platform === "macos" && event.metaKey && !event.ctrlKey && !event.altKey
      && event.key.toLowerCase() === "t";
    if (!event.shiftKey && ((unmodified && event.key === "F4") || macCycle)) return cycle();
    if (enabled && !field.current?.readOnly && unmodified && !event.shiftKey && event.key === "F2" && draft.value.startsWith("=")) {
      setDraft({ ...draft, editCaret: !draft.editCaret, reference: null });
      return true;
    }
    const controlSheet = event.ctrlKey && !event.altKey && !event.metaKey
      && (event.key === "PageUp" || event.key === "PageDown");
    const optionSheet = platform === "macos" && event.altKey && !event.ctrlKey && !event.metaKey
      && (event.key === "ArrowLeft" || event.key === "ArrowRight");
    if (!event.shiftKey && onBrowseSheet && (controlSheet || optionSheet) && beforeSwitch()) {
      onBrowseSheet(event.key === "PageUp" || event.key === "ArrowLeft" ? -1 : 1);
      return true;
    }
    if (pending || !unmodified || !arrows.includes(event.key)) return false;
    const insertion = slot();
    if (!insertion) return false;
    const previous = draft.reference?.sheet === range.sheet ? draft.reference : null;
    const next = moveInSheet(event, previous?.last ?? cursor, range.window);
    const { start } = range;
    if (next.row < start.row || next.row >= start.row + ROWS
      || next.column < start.column || next.column >= start.column + COLUMNS) return true;
    pick({ value: draft.value, slot: insertion }, event.shiftKey ? previous?.first ?? cursor : next, next);
    const target = grid.current?.querySelector('[data-address="' + columnName(next.column) + (next.row + 1) + '"]');
    target?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
    return true;
  }

  function hitCell(event, capture) {
    const grid = event.currentTarget;
    const target = capture ? grid.ownerDocument.elementFromPoint?.(event.clientX, event.clientY) ?? event.target : event.target;
    const cell = target.closest?.("td[data-address]");
    return cell && grid.contains(cell) ? a1Cell(cell.dataset.address) : null;
  }

  function drag(event) {
    const held = gesture.current;
    if (!held || held.id !== event.pointerId) return;
    const last = hitCell(event, true);
    if (!last || (last.row === held.last.row && last.column === held.last.column)) return;
    held.last = last;
    pick(held, held.first, last);
  }

  const pointerEvents = {
    onPointerDown(event) {
      if (pending || event.button !== 0 || event.altKey || event.ctrlKey || event.metaKey
        || event.target.closest("input, button")) return;
      const insertion = slot();
      const first = insertion && hitCell(event, false);
      if (!first) return;
      event.preventDefault();
      gesture.current = { id: event.pointerId, value: draft.value, slot: insertion, first, last: first };
      try {
        event.currentTarget.setPointerCapture?.(event.pointerId);
      } catch {
        // Programmatically delivered clicks may have no active OS pointer.
      }
      pick(gesture.current, first, first);
    },
    onPointerMove: drag,
    onPointerUp(event) {
      if (gesture.current?.id !== event.pointerId) return;
      drag(event);
      gesture.current = null;
    },
    onPointerCancel() { gesture.current = null; },
    onLostPointerCapture() { gesture.current = null; },
  };

  return {
    field, pointerEvents, beforeSwitch, switchSheet, cycle, onKeyDown,
    onComposition: (value) => { composing.current = value; },
    keepDraft,
  };
}
