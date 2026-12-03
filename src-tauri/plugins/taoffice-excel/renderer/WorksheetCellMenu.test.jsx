import * as React from "react";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, expect, it, vi } from "vitest";

let Worksheet;

function stubHost() {
  vi.stubGlobal("__taomniHost", {
    React,
    ui: {
      AnchoredMenu: ({ items, testId, onClose }) => <div role="menu" data-testid={testId} tabIndex={-1}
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
  stubHost();
  ({ Worksheet } = await import("./Worksheet.jsx"));
  vi.unstubAllGlobals();
});

beforeEach(stubHost);
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

function mount({ permitted = true, canFilter = true, filtered = false, cutRange = null } = {}) {
  const actions = {
    copy: vi.fn(),
    cut: vi.fn(),
    paste: vi.fn(),
    clear: vi.fn(),
    toggleFilter: vi.fn(),
    openSort: vi.fn(),
    cancelCut: vi.fn(),
  };
  const range = {
    start: { row: 0, column: 0 },
    sheet: "Output",
    window: {
      rows: 3,
      columns: 3,
      cells: [
        { row: 0, column: 0, value: "5000", editType: "number", typedValue: { kind: "number", value: 5000 } },
        { row: 0, column: 1, value: "7000", editType: "number", typedValue: { kind: "number", value: 7000 } },
        { row: 1, column: 0, value: "400", editType: "number", typedValue: { kind: "number", value: 400 } },
        { row: 1, column: 1, value: "323", editType: "number", typedValue: { kind: "number", value: 323 } },
      ],
    },
  };
  function Grid() {
    const [cursor, move] = React.useState(range.start);
    return <Worksheet range={range} cursor={cursor} move={move} active pending={false}
      label={(_, en) => en} platform="linux" editor={{
        permitted,
        edits: new Map(),
        formulaBar: true,
        cutRange,
        cancelCut: actions.cancelCut,
        clear: actions.clear,
        apply: vi.fn(() => true),
        contextMenu: {
          canEdit: permitted,
          canFilter: permitted && canFilter,
          filtered,
          copy: actions.copy,
          cut: actions.cut,
          paste: actions.paste,
          toggleFilter: actions.toggleFilter,
          openSort: actions.openSort,
        },
      }} />;
  }
  render(<Grid />);
  return actions;
}

function cell(address) {
  return screen.getAllByRole("gridcell").find((el) => el.dataset.address === address);
}

it("selects an unselected cell on right-click, preserves a multi-cell range, and returns focus on Escape", () => {
  const actions = mount();
  fireEvent.click(cell("A1"));
  fireEvent.contextMenu(cell("B2"), { clientX: 120, clientY: 90 });
  expect(screen.getByTestId("taoffice-excel-cell-menu")).toBeVisible();
  expect(cell("B2")).toHaveAttribute("aria-selected", "true");
  expect(cell("A1")).toHaveAttribute("aria-selected", "false");

  fireEvent.keyDown(screen.getByTestId("taoffice-excel-cell-menu"), { key: "Escape" });
  expect(screen.queryByTestId("taoffice-excel-cell-menu")).toBeNull();
  expect(document.activeElement).toBe(cell("B2"));

  // Extend selection A1:B1 and right-click inside it: range stays intact.
  fireEvent.click(cell("A1"));
  fireEvent.keyDown(cell("A1"), { key: "ArrowRight", shiftKey: true });
  expect(cell("A1")).toHaveAttribute("aria-selected", "true");
  expect(cell("B1")).toHaveAttribute("aria-selected", "true");
  fireEvent.contextMenu(cell("A1"), { clientX: 60, clientY: 50 });
  expect(cell("A1")).toHaveAttribute("aria-selected", "true");
  expect(cell("B1")).toHaveAttribute("aria-selected", "true");
  fireEvent.click(screen.getByTestId("taoffice-excel-context-copy"));
  expect(actions.copy).toHaveBeenCalledOnce();
  expect(actions.copy.mock.calls[0][0]).toBe("5000\t7000");
  expect(document.activeElement).toBe(cell("B1"));
});

it("opens from Shift+F10, invokes cut/paste/clear/filter/sort, and disables edits when read-only", () => {
  const actions = mount({ filtered: true, cutRange: { sheetId: "Output", start: { row: 0, column: 0 }, end: { row: 0, column: 0 } } });
  expect(cell("A1")).toHaveAttribute("data-cut-cell", "true");
  fireEvent.keyDown(cell("A1"), { key: "Escape" });
  expect(actions.cancelCut).toHaveBeenCalledOnce();

  fireEvent.keyDown(cell("A1"), { key: "F10", shiftKey: true });
  expect(screen.getByTestId("taoffice-excel-context-filter")).toHaveAttribute("aria-checked", "true");
  fireEvent.click(screen.getByTestId("taoffice-excel-context-cut"));
  expect(actions.cut).toHaveBeenCalledOnce();

  fireEvent.contextMenu(cell("B2"), { clientX: 90, clientY: 90 });
  fireEvent.click(screen.getByTestId("taoffice-excel-context-paste"));
  expect(actions.paste).toHaveBeenCalledWith("Output", { row: 1, column: 1 });

  fireEvent.contextMenu(cell("B2"), { clientX: 90, clientY: 90 });
  fireEvent.click(screen.getByTestId("taoffice-excel-context-clear"));
  expect(actions.clear).toHaveBeenCalledWith("Output", { row: 1, column: 1 }, { row: 1, column: 1 });

  fireEvent.contextMenu(cell("B2"), { clientX: 90, clientY: 90 });
  fireEvent.click(screen.getByTestId("taoffice-excel-context-filter"));
  expect(actions.toggleFilter).toHaveBeenCalledOnce();

  fireEvent.contextMenu(cell("B2"), { clientX: 90, clientY: 90 });
  fireEvent.click(screen.getByTestId("taoffice-excel-context-sort"));
  expect(actions.openSort).toHaveBeenCalledWith(cell("B2"));

  cleanup();
  mount({ permitted: false });
  fireEvent.contextMenu(cell("A1"), { clientX: 50, clientY: 50 });
  expect(screen.getByTestId("taoffice-excel-context-copy")).not.toBeDisabled();
  for (const id of ["taoffice-excel-context-cut", "taoffice-excel-context-paste",
    "taoffice-excel-context-clear", "taoffice-excel-context-filter", "taoffice-excel-context-sort"]) {
    expect(screen.getByTestId(id)).toBeDisabled();
  }
});
