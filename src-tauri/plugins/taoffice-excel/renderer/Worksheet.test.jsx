import * as React from "react";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeAll, expect, it, vi } from "vitest";

let Worksheet;
beforeAll(async () => {
  vi.stubGlobal("__taomniHost", { React });
  ({ Worksheet } = await import("./Worksheet.jsx"));
  vi.unstubAllGlobals();
});
afterEach(cleanup);

function mount(permitted = true, apply = vi.fn(() => true), platform = "windows") {
  const range = { start: { row: 0, column: 0 }, sheet: "Orders", window: { rows: 3, columns: 3, cells: [
    { row: 0, column: 0, value: "Keyboard", editType: "string" },
    { row: 1, column: 0, value: "12", editType: "number" },
    { row: 1, column: 1, value: "24", formula: "A2*2", editType: "input", typedValue: { kind: "number", value: 24 } },
    { row: 1, column: 2, value: "", editType: "input" },
  ] } };
  function Grid() {
    const [cursor, move] = React.useState(range.start);
    return <Worksheet range={range} cursor={cursor} move={move} active pending={false}
      label={(_, en) => en} platform={platform} editor={{ permitted, edits: new Map(), apply, formulaBar: true }} />;
  }
  render(<Grid />);
  return apply;
}

function cell(address) {
  return screen.getAllByRole("gridcell").find(el => el.dataset.address === address);
}

it("edits in the selected cell and commits vertically or horizontally with modifiers", () => {
  const apply = mount();
  fireEvent.keyDown(cell("A1"), { key: "F2" });
  let input = screen.getByRole("textbox", { name: "Edit cell A1" });
  expect(input.closest("td")).toBe(cell("A1"));
  expect([input.selectionStart, input.selectionEnd]).toEqual([8, 8]);
  fireEvent.change(input, { target: { value: "Keys" } });
  expect(screen.getByTestId("taoffice-excel-formula").value).toBe("Keys");
  fireEvent.keyDown(input, { key: "Enter" });
  expect(apply).toHaveBeenCalledWith("Orders", "A1", "Keyboard", "Keys", { row: 0, column: 0 });
  expect(document.activeElement).toBe(cell("A2"));
  fireEvent.doubleClick(cell("A2"));
  input = screen.getByRole("textbox", { name: "Edit cell A2" });
  fireEvent.keyDown(input, { key: "Tab" });
  expect(document.activeElement).toBe(cell("B2"));
  fireEvent.keyDown(cell("B2"), { key: "ArrowLeft" });
  fireEvent.keyDown(cell("A2"), { key: "F2" });
  fireEvent.keyDown(screen.getByTestId("taoffice-excel-input"), { key: "Enter", shiftKey: true });
  expect(document.activeElement).toBe(cell("A1"));
});

it("keeps caret, draft and selection owned by the editor while composing or invalid", () => {
  const apply = mount();
  fireEvent.keyDown(cell("A1"), { key: "ArrowDown" });
  fireEvent.doubleClick(cell("A2"));
  const input = screen.getByTestId("taoffice-excel-input");
  fireEvent.change(input, { target: { value: "Invalid" } });
  for (const key of ["Escape", "Enter", "Tab", "ArrowRight"]) {
    fireEvent.keyDown(input, { key, keyCode: 229 });
    expect(document.activeElement).toBe(input);
  }
  fireEvent.keyDown(input, { key: "Enter" });
  expect(input.getAttribute("aria-invalid")).toBe("true");
  fireEvent.blur(input);
  fireEvent.click(cell("B2"));
  expect(screen.getByTestId("taoffice-excel-input").value).toBe("Invalid");
  fireEvent.keyDown(input, { key: "Escape" });
  expect(document.activeElement).toBe(cell("A2"));
  expect(apply).not.toHaveBeenCalled();
});

it("navigates a read-only workbook and ignores double-click and F2 on protected cells", () => {
  mount(false);
  fireEvent.keyDown(cell("A1"), { key: "Enter" });
  fireEvent.keyDown(cell("A2"), { key: "ArrowRight" });
  expect(document.activeElement).toBe(cell("B2"));
  fireEvent.doubleClick(cell("B2"));
  fireEvent.keyDown(cell("B2"), { key: "F2" });
  expect(screen.queryByTestId("taoffice-excel-input")).toBeNull();
  const formula = screen.getByTestId("taoffice-excel-formula");
  expect(formula.value).toBe("=A2*2");
  expect(formula.readOnly).toBe(true);
  expect(screen.getByRole("button", { name: "Commit cell edit" }).disabled).toBe(true);
});

it("keeps the formula input mounted, mirrors drafts, and cancels or commits via the formula bar", () => {
  const apply = mount();
  fireEvent.click(cell("B2"));
  const formula = screen.getByRole("textbox", { name: "Cell value or formula" });
  expect(formula.value).toBe("=A2*2");
  expect(cell("B2").textContent).toBe("24");
  expect(cell("B2").dataset.cellType).toBe("number");

  act(() => formula.focus());
  const cancel = screen.getByRole("button", { name: "Cancel cell edit" });
  const commit = screen.getByRole("button", { name: "Commit cell edit" });
  expect(cancel.disabled).toBe(false);
  expect(commit.disabled).toBe(false);
  expect(cell("B2").textContent).toBe("=A2*2");
  fireEvent.change(formula, { target: { value: "=A2*3" } });
  expect(screen.getByTestId("taoffice-excel-formula")).toBe(formula);
  expect(cell("B2").textContent).toBe("=A2*3");
  fireEvent.keyDown(formula, { key: "Enter", isComposing: true });
  expect(apply).not.toHaveBeenCalled();
  fireEvent.click(cancel);
  expect(document.activeElement).toBe(cell("B2"));
  expect(cell("B2").textContent).toBe("24");
  expect(formula.value).toBe("=A2*2");
  expect(apply).not.toHaveBeenCalled();

  act(() => formula.focus());
  fireEvent.change(formula, { target: { value: "=A2*4" } });
  fireEvent.click(commit);
  expect(apply).toHaveBeenCalledExactlyOnceWith("Orders", "B2", "24", "=A2*4", { row: 1, column: 1 });
  expect(document.activeElement).toBe(cell("B2"));
});

it("types over a selected cell and keeps its inline draft in sync with the formula field", () => {
  const apply = mount();
  fireEvent.keyDown(cell("A1"), { key: "N", shiftKey: true });
  const inline = screen.getByRole("textbox", { name: "Edit cell A1" });
  expect(inline.value).toBe("N");
  fireEvent.change(inline, { target: { value: "New" } });
  expect(screen.getByTestId("taoffice-excel-formula").value).toBe("New");
  fireEvent.keyDown(inline, { key: "Tab" });
  expect(document.activeElement).toBe(cell("B1"));
  expect(apply).toHaveBeenCalledExactlyOnceWith("Orders", "A1", "Keyboard", "New", { row: 0, column: 0 });
});

it("commits a formula draft to its original cell while a pointer selects another cell", async () => {
  let resolve;
  const apply = mount(true, vi.fn(() => new Promise((accept) => { resolve = accept; })));
  fireEvent.click(cell("B2"));
  const formula = screen.getByTestId("taoffice-excel-formula");
  act(() => formula.focus());
  fireEvent.change(formula, { target: { value: "=A2*3" } });
  act(() => cell("A2").focus());
  expect(formula.readOnly).toBe(true);
  await act(async () => resolve(true));
  expect(apply).toHaveBeenCalledExactlyOnceWith("Orders", "B2", "24", "=A2*3", { row: 1, column: 1 });
  expect(document.activeElement).toBe(cell("A2"));
  expect(cell("A2").getAttribute("aria-selected")).toBe("true");
  expect(formula.value).toBe("12");
});

it("points to a cell or range without moving the edit target and cycles anchors only outside IME", () => {
  const apply = mount(true, vi.fn(() => true), "macos");
  fireEvent.click(cell("C2"));
  const formula = screen.getByTestId("taoffice-excel-formula");
  act(() => formula.focus());
  fireEvent.change(formula, { target: { value: "=SUM(" } });
  formula.setSelectionRange(5, 5);
  fireEvent.compositionStart(formula);
  fireEvent.pointerDown(cell("B2"), { button: 0, pointerId: 1 });
  expect(formula.value).toBe("=SUM(");
  fireEvent.compositionEnd(formula);
  fireEvent.keyDown(formula, { key: "ArrowLeft" });
  expect(formula.value).toBe("=SUM(B2");
  fireEvent.keyDown(formula, { key: "ArrowDown", shiftKey: true });
  expect(formula.value).toBe("=SUM(B2:B3");
  expect(cell("B2").dataset.referenceTop).toBe("true");
  expect(cell("B3").dataset.referenceBottom).toBe("true");
  expect(cell("C2").getAttribute("aria-selected")).toBe("true");
  fireEvent.keyDown(formula, { key: "F4", keyCode: 229 });
  expect(formula.value).toBe("=SUM(B2:B3");
  fireEvent.keyDown(formula, { key: "t", metaKey: true });
  expect(formula.value).toBe("=SUM($B$2:$B$3");
  fireEvent.click(screen.getByRole("button", { name: "Cycle reference type" }));
  expect(formula.value).toBe("=SUM(B$2:B$3");
  expect(apply).not.toHaveBeenCalled();
  fireEvent.keyDown(formula, { key: "Escape" });
  expect(cell("B2").dataset.formulaReference).toBeUndefined();
  expect(document.activeElement).toBe(cell("C2"));
  expect(apply).not.toHaveBeenCalled();
});
