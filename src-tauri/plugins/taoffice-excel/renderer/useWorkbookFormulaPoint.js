import { columnName } from "./workbook.js";
import { a1Cell } from "./workbookSortReferences.js";
import { cycleFormulaReference, formulaPointSlot, pointReference, replaceFormulaReference } from "./workbookFormulaPoint.js";
import { advanceReferenceSelection, containsProjectedCell } from "./workbookReferenceNavigation.js";

const { React } = globalThis.__taomniHost;
const arrows = ["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"];

export function useWorkbookFormulaPoint({ draft, setDraft, active, pending, range, cursor, grid, sheetId, sheetName,
  platform, projectionFailed, setReferenceViewport, onBrowseSheet }) {
  const field = React.useRef(null);
  const gesture = React.useRef(null);
  const composing = React.useRef(false);
  const appliedCaret = React.useRef(null);
  const navigation = React.useRef(null);
  const enabled = active && draft?.type === "input";

  React.useLayoutEffect(() => {
    if (enabled && draft.caret && draft.caret !== appliedCaret.current && field.current) {
      appliedCaret.current = draft.caret;
      field.current.setSelectionRange(draft.caret.start, draft.caret.end);
      if (draft.caret.focus) field.current.focus({ preventScroll: true });
    }
    if (!enabled) {
      gesture.current = null;
      composing.current = false;
      navigation.current = null;
    }
  }, [draft?.caret, enabled]);

  function slot() {
    const input = field.current;
    if (!enabled || draft.editCaret || composing.current || !input || input.readOnly) return null;
    return formulaPointSlot(input.value, input.selectionStart, input.selectionEnd, draft.reference);
  }

  function update(result, reference = null, focus = false) {
    setDraft({ ...draft, value: result.value,
      reference: reference && { ...reference, start: result.start, end: result.end },
      caret: { start: result.end, end: result.end, focus },
    });
  }

  function pick(selection, first, last) {
    const name = range.sheet === draft.sheet ? null : sheetName;
    const result = replaceFormulaReference(selection.value, selection.slot, pointReference(first, last, name));
    if (result.value.length > field.current.maxLength) return false;
    update(result, { sheet: range.sheet, first, last });
    return true;
  }

  function cycle() {
    cancelNavigation();
    const input = field.current;
    if (!enabled || composing.current || !input || input.readOnly) return false;
    const result = cycleFormulaReference(input.value, input.selectionStart, input.selectionEnd);
    if (!result || result.value.length > input.maxLength) return false;
    const selected = draft.reference?.start === result.start ? draft.reference : null;
    update(result, selected, true);
    return true;
  }

  function beforeSwitch() {
    return Boolean(slot());
  }

  function switchSheet() {
    cancelNavigation();
    if (!beforeSwitch()) return;
    const input = field.current;
    setDraft({ ...draft, place: "formula", browsingSheets: true,
      caret: { start: input.selectionStart, end: input.selectionEnd, focus: true } });
  }

  function cancelNavigation() {
    navigation.current = null;
  }

  function projectNavigation() {
    const request = navigation.current;
    if (!request || request.sheet !== range.sheet || projectionFailed) return;
    const { changed, request: next } = advanceReferenceSelection(request, range);
    if (changed && !pick(request, request.first, request.last)) {
      cancelNavigation();
      return;
    }
    if (!next) {
      cancelNavigation();
      return;
    }
    if (!setReferenceViewport) {
      cancelNavigation();
      return;
    }
    if (draft.place === "cell" && !containsProjectedCell(range, next)) {
      const input = field.current;
      setDraft((current) => current && { ...current, place: "formula", caret: {
        start: current.caret?.start ?? input.selectionStart,
        end: current.caret?.end ?? input.selectionEnd,
        focus: true,
      } });
    }
    setReferenceViewport(next);
  }

  React.useLayoutEffect(() => {
    if (projectionFailed) {
      cancelNavigation();
      return;
    }
    if (enabled && !pending && navigation.current?.sheet === sheetId) projectNavigation();
  }, [enabled, pending, range, projectionFailed, sheetId]);

  React.useLayoutEffect(() => {
    const reference = draft?.reference;
    if (!enabled || pending || reference?.sheet !== range.sheet) return;
    const { row, column } = reference.last;
    const target = grid.current?.querySelector('[data-address="' + columnName(column) + (row + 1) + '"]');
    target?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  }, [draft?.reference, enabled, pending, range, grid]);

  function keepDraft(target) {
    if (gesture.current) return true;
    if (target?.dataset?.testid === "taoffice-excel-sheet") return beforeSwitch();
    return enabled && target?.dataset?.testid === "taoffice-excel-reference-toggle";
  }

  function onKeyDown(event) {
    if (composing.current) return false;
    const unmodified = !event.altKey && !event.metaKey && !event.ctrlKey;
    const macCycle = platform === "macos" && event.metaKey && !event.ctrlKey && !event.altKey
      && event.key.toLowerCase() === "t";
    if (!event.shiftKey && ((unmodified && event.key === "F4") || macCycle)) return cycle();
    if (enabled && !field.current?.readOnly && unmodified && !event.shiftKey && event.key === "F2" && draft.value.startsWith("=")) {
      cancelNavigation();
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
    if (!unmodified || !arrows.includes(event.key)) return false;
    const insertion = slot();
    if (!insertion) return false;
    const previous = draft.reference?.sheet === sheetId && draft.reference;
    const request = navigation.current ?? {
      value: draft.value, slot: insertion, sheet: sheetId, first: previous?.first,
      last: previous?.last ?? cursor, keys: [],
    };
    if (request.keys.length >= 128) return true;
    request.keys.push({ key: event.key, shiftKey: event.shiftKey });
    navigation.current = request;
    if (!pending) projectNavigation();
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
      cancelNavigation();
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
    field, pointerEvents, beforeSwitch, switchSheet, cycle, onKeyDown, cancelNavigation,
    onComposition(value) {
      composing.current = value;
      if (value) cancelNavigation();
    },
    keepDraft,
  };
}
