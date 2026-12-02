import * as React from "react";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, expect, it, vi } from "vitest";
import { COLUMNS, ROWS, XLSX_COLUMNS, XLSX_ROWS } from "./workbook.js";

let WorkbookWorkspace;
beforeAll(async () => {
  vi.stubGlobal("__taomniHost", { React });
  ({ WorkbookWorkspace } = await import("./WorkbookWorkspace.jsx"));
  vi.unstubAllGlobals();
});

beforeEach(() => {
  vi.stubGlobal("ResizeObserver", class {
    observe() {}
    disconnect() {}
  });
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

function workbook() {
  const requests = [];
  const apply = vi.fn();
  const session = {
    sheets: ["Totals", "Inventory"].map((name) => ({ name, sheetId: name, editable: true })),
    revision: 0, identity: 0,
    call(operation, input) {
      if (operation === "apply") return apply(input);
      expect(operation).toBe("view");
      return new Promise((resolve) => requests.push({ ...input, resolve }));
    },
  };
  render(<WorkbookWorkspace session={session} source={{ name: "quarterly.xlsx", platform: "linux", saveCopy() {} }}
    active label={(_, en) => en} />);
  return {
    apply,
    async project(index, hiddenRows = []) {
      const request = requests[index];
      const { row, column, pointing } = request;
      const rows = pointing ? XLSX_ROWS : 35;
      const columns = pointing ? XLSX_COLUMNS : 13;
      const cells = Array.from({ length: Math.min(ROWS, rows - row) }, (_, offset) =>
        Array.from({ length: Math.min(COLUMNS, columns - column) }, (_, left) =>
          ({ row: row + offset, column: column + left, editType: "input", value: "" }))).flat();
      await act(async () => request.resolve({ rows, columns, cells, hiddenRows, revision: 0 }));
    },
    requests,
  };
}

function cell(address) {
  return screen.getByTestId("taoffice-excel-grid").querySelector('[data-address="' + address + '"]');
}

function target(address) {
  const name = screen.getByTestId("taoffice-excel-cell-address");
  act(() => name.focus());
  fireEvent.change(name, { target: { value: address } });
  fireEvent.keyDown(name, { key: "Enter" });
}

function enterPrefix(input) {
  const value = "=COUNTA(";
  act(() => input.focus());
  fireEvent.change(input, { target: { value } });
  input.setSelectionRange(value.length, value.length);
}

it("moves the live editor to the formula bar and extends a queued selection past a hidden row", async () => {
  const { apply, project, requests } = workbook();
  await project(0);
  target("L32");
  fireEvent.keyDown(cell("L32"), { key: "F2" });
  const inline = screen.getByTestId("taoffice-excel-input");
  enterPrefix(inline);
  fireEvent.keyDown(inline, { key: "ArrowRight" });
  const formula = screen.getByTestId("taoffice-excel-formula");
  expect(document.activeElement).toBe(formula);
  expect(requests[1]).toMatchObject({ sheetId: "Totals", row: 0, column: 12, pointing: true });
  fireEvent.keyDown(formula, { key: "ArrowDown", shiftKey: true });
  fireEvent.keyDown(formula, { key: "ArrowDown", shiftKey: true });
  await project(1);
  expect(formula.value).toBe("=COUNTA(M32");
  expect(requests[2]).toMatchObject({ sheetId: "Totals", row: 32, column: 12, pointing: true });
  await project(2, [32]);
  expect(document.activeElement).toBe(formula);
  expect(formula.value).toBe("=COUNTA(M32:M35");
  expect(cell("M33")).toBeNull();
  expect(cell("M35").dataset.referenceBottom).toBe("true");
  expect(screen.getByTestId("taoffice-excel-cell-address").value).toBe("L32");
  fireEvent.keyDown(formula, { key: "Escape" });
  await project(3);
  expect(cell("L32")).toBe(document.activeElement);
  expect(formula.value).toBe("");
  expect(apply).not.toHaveBeenCalled();
});

it("applies queued arrows only to the current sheet and discards abandoned views after switching or cancelling", async () => {
  const { apply, project, requests } = workbook();
  await project(0);
  target("L32");
  const formula = screen.getByTestId("taoffice-excel-formula");
  enterPrefix(formula);
  fireEvent.keyDown(formula, { key: "ArrowRight" });
  fireEvent.keyDown(formula, { key: "PageDown", ctrlKey: true });
  fireEvent.keyDown(formula, { key: "ArrowDown" });
  expect(requests[2]).toMatchObject({ sheetId: "Inventory", row: 0, column: 0 });
  await project(1);
  expect(formula.value).toBe("=COUNTA(");
  await project(2);
  expect(formula.value).toBe("=COUNTA(Inventory!A2");
  expect(cell("A2").dataset.formulaReference).toBe("true");
  fireEvent.keyDown(formula, { key: "PageUp", ctrlKey: true });
  fireEvent.keyDown(formula, { key: "ArrowLeft" });
  fireEvent.keyDown(formula, { key: "PageDown", ctrlKey: true });
  await project(4);
  await project(3);
  expect(screen.getByTestId("taoffice-excel-grid").dataset.sheet).toBe("Inventory");
  expect(formula.value).toBe("=COUNTA(Inventory!A2");
  fireEvent.keyDown(formula, { key: "PageUp", ctrlKey: true });
  fireEvent.keyDown(formula, { key: "ArrowRight" });
  fireEvent.keyDown(formula, { key: "Escape" });
  await project(5);
  expect(screen.getByTestId("taoffice-excel-grid").dataset.sheet).toBe("Totals");
  expect(formula.value).toBe("");
  expect(cell("L32")).toBe(document.activeElement);
  expect(apply).not.toHaveBeenCalled();
});
