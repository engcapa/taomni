import * as React from "react";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, expect, it, vi } from "vitest";
import { initWasm } from "@betteroffice/xlsx";
import { createDocument } from "./createDocument.js";
import { WorkbookSession } from "./workbookSession.js";
import { nextWorksheetName, validateSheetName } from "./workbookStructure.js";

let Worksheet;
let WorksheetTabMenu;

function stubHost() {
  vi.stubGlobal("__taomniHost", {
    React,
    ui: {
      AnchoredMenu: ({ items, testId, ariaLabel, onClose }) => <div role="menu" aria-label={ariaLabel}
        data-testid={testId} tabIndex={-1}
        onKeyDown={(event) => { if (event.key === "Escape") onClose("escape"); }}>
        {items.filter((item) => !item.separator).map((item) => <button key={item.testId} type="button"
          role={item.checked !== undefined ? "menuitemcheckbox" : "menuitem"}
          aria-checked={item.checked} disabled={item.disabled} data-testid={item.testId}
          onClick={() => { item.onClick(); onClose("action"); }}>{item.label}</button>)}
      </div>,
    },
  });
}

beforeAll(async () => {
  await initWasm();
  stubHost();
  ({ Worksheet } = await import("./Worksheet.jsx"));
  ({ WorksheetTabMenu } = await import("./WorksheetTabMenu.jsx"));
  vi.unstubAllGlobals();
});

beforeEach(stubHost);
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

it("validates Excel worksheet names and picks unique default names", () => {
  expect(nextWorksheetName(["Sheet1", "Summary"])).toBe("Sheet2");
  expect(validateSheetName(" Q4 Notes ", ["Sheet1"])).toBe("Q4 Notes");
  expect(() => validateSheetName("Bad/Name", ["Sheet1"])).toThrow();
  expect(() => validateSheetName("'Leading", ["Sheet1"])).toThrow();
  expect(() => validateSheetName("sheet1", ["Sheet1"])).toThrow();
  expect(validateSheetName("Sheet1", ["Sheet1"], 0)).toBe("Sheet1");
});

it("supports row height, row/column visibility, row/column insert/delete, and sheet lifecycle in WorkbookSession with undo/redo and save", () => {
  const session = new WorkbookSession(createDocument("xlsx"));
  try {
    let state = session.state();
    const sheetId = state.sheets[0].sheetId;
    state = session.apply({ revision: state.revision, sheetId, start: { row: 0, column: 0 }, inputs: [["Header"], ["Row1"], ["Row2"]] });
    state = session.setRowHeight({ revision: state.revision, sheetId, first: 1, last: 1, height: 32 });
    expect(session.view({ sheetId, row: 0, column: 0 }).rowHeights[1]).toBeGreaterThanOrEqual(38);

    state = session.setRowsHidden({ revision: state.revision, sheetId, rows: [1], hidden: true });
    expect(session.view({ sheetId, row: 0, column: 0 }).hiddenRows).toContain(1);
    state = session.setRowsHidden({ revision: state.revision, sheetId, rows: [1], hidden: false });
    expect(session.view({ sheetId, row: 0, column: 0 }).hiddenRows).not.toContain(1);

    state = session.setColumnsHidden({ revision: state.revision, sheetId, columns: [1], hidden: true });
    expect(session.view({ sheetId, row: 0, column: 0 }).hiddenColumns).toContain(1);
    state = session.setColumnsHidden({ revision: state.revision, sheetId, columns: [1], hidden: false });
    expect(session.view({ sheetId, row: 0, column: 0 }).hiddenColumns).not.toContain(1);

    state = session.mutateRowsOrColumns({ revision: state.revision, sheetId, op: "insertRows", at: 1, count: 1 });
    let cells = session.view({ sheetId, row: 0, column: 0 }).cells;
    expect(cells.find((c) => c.row === 1 && c.column === 0)?.value).toBe("");
    expect(cells.find((c) => c.row === 2 && c.column === 0)?.value).toBe("Row1");

    state = session.mutateRowsOrColumns({ revision: state.revision, sheetId, op: "deleteRows", at: 1, count: 1 });
    cells = session.view({ sheetId, row: 0, column: 0 }).cells;
    expect(cells.find((c) => c.row === 1 && c.column === 0)?.value).toBe("Row1");

    state = session.mutateSheet({ revision: state.revision, action: "add", index: 1 });
    expect(state.sheets.map((s) => s.name)).toEqual(["Sheet1", "Sheet2"]);
    state = session.mutateSheet({ revision: state.revision, action: "rename", index: 1, name: "Budget" });
    expect(state.sheets.map((s) => s.name)).toEqual(["Sheet1", "Budget"]);
    state = session.mutateSheet({ revision: state.revision, action: "move", index: 1, to: 0 });
    expect(state.sheets.map((s) => s.name)).toEqual(["Budget", "Sheet1"]);

    // Undo move restores original order; redo restores moved order.
    state = session.move({ revision: state.revision, direction: "undo" });
    expect(state.sheets.map((s) => s.name)).toEqual(["Sheet1", "Budget"]);
    state = session.move({ revision: state.revision, direction: "redo" });
    expect(state.sheets.map((s) => s.name)).toEqual(["Budget", "Sheet1"]);

    const saved = session.save({ revision: state.revision });
    const reopened = new WorkbookSession(saved);
    try {
      expect(reopened.sheets.map((s) => s.name)).toEqual(["Budget", "Sheet1"]);
      expect(reopened.view({ sheetId: reopened.sheets[1].sheetId, row: 0, column: 0 }).rowHeights[1]).toBeGreaterThanOrEqual(38);
    } finally {
      reopened.dispose();
    }

    state = session.mutateSheet({ revision: state.revision, action: "remove", index: 0 });
    expect(state.sheets.map((s) => s.name)).toEqual(["Sheet1"]);
  } finally {
    session.dispose();
  }
});

it("selects row and column bands from headers and triggers row/column/sheet context menus", () => {
  const headerActions = {
    canEdit: true,
    mutate: vi.fn(),
    hideRows: vi.fn(),
    hideColumns: vi.fn(),
    openSize: vi.fn(),
  };
  const contextActions = {
    canEdit: true,
    canFilter: true,
    filtered: false,
    copy: vi.fn(),
    cut: vi.fn(),
    paste: vi.fn(),
    toggleFilter: vi.fn(),
    openSort: vi.fn(),
  };
  const range = {
    start: { row: 0, column: 0 },
    sheet: "sheet:0",
    window: {
      rows: 3,
      columns: 3,
      hiddenRows: [2],
      hiddenColumns: [],
      rowHeights: [20, 20, 0],
      columnWidths: [64, 64, 64],
      cells: [
        { row: 0, column: 0, value: "A1", editType: "input" },
        { row: 0, column: 1, value: "B1", editType: "input" },
        { row: 1, column: 0, value: "A2", editType: "input" },
        { row: 1, column: 1, value: "B2", editType: "input" },
      ],
    },
  };
  function Grid() {
    const [cursor, move] = React.useState(range.start);
    return <Worksheet range={range} cursor={cursor} move={move} active pending={false}
      label={(_, en) => en} platform="linux" editor={{
        permitted: true, edits: new Map(), formulaBar: true, clear: vi.fn(), apply: vi.fn(() => true),
        contextMenu: contextActions, headerMenu: headerActions,
      }} />;
  }
  render(<Grid />);

  const rowHeader2 = screen.getAllByTestId("taoffice-excel-row-header").find((el) => el.dataset.row === "2");
  fireEvent.contextMenu(rowHeader2, { clientX: 20, clientY: 60 });
  expect(screen.getByTestId("taoffice-excel-header-menu")).toBeVisible();
  expect(screen.getByTestId("taoffice-excel-row-unhide")).not.toBeDisabled();
  fireEvent.click(screen.getByTestId("taoffice-excel-row-insert-above"));
  expect(headerActions.mutate).toHaveBeenCalledWith("insertRows", 1, 1);

  fireEvent.contextMenu(rowHeader2, { clientX: 20, clientY: 60 });
  fireEvent.click(screen.getByTestId("taoffice-excel-row-height"));
  expect(headerActions.openSize).toHaveBeenCalledWith("row", 1, 1, 15, rowHeader2);

  const colHeaderB = screen.getAllByTestId("taoffice-excel-column-header").find((el) => el.dataset.column === "B");
  fireEvent.contextMenu(colHeaderB, { clientX: 110, clientY: 20 });
  expect(screen.getByTestId("taoffice-excel-col-unhide")).toBeDisabled();
  fireEvent.click(screen.getByTestId("taoffice-excel-col-hide"));
  expect(headerActions.hideColumns).toHaveBeenCalledWith([1], true);

  // Sheet tab context menu disables Delete on a single sheet and invokes Insert/Rename/Move.
  const tab = document.createElement("button");
  document.body.append(tab);
  const tabCmds = { canEdit: true, insert: vi.fn(), openRename: vi.fn(), remove: vi.fn(), move: vi.fn() };
  render(<WorksheetTabMenu request={{ index: 0, count: 1, editable: true, trigger: tab, point: { x: 40, y: 500 } }}
    close={() => {}} commands={tabCmds} label={(_, en) => en} />);
  expect(screen.getByTestId("taoffice-excel-sheet-delete")).toBeDisabled();
  expect(screen.getByTestId("taoffice-excel-sheet-move-left")).toBeDisabled();
  expect(screen.getByTestId("taoffice-excel-sheet-move-right")).toBeDisabled();
  fireEvent.click(screen.getByTestId("taoffice-excel-sheet-insert"));
  expect(tabCmds.insert).toHaveBeenCalledWith(1);
  tab.remove();
});
