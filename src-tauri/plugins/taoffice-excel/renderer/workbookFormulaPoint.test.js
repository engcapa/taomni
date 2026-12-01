import { describe, expect, it } from "vitest";
import { cycleFormulaReference, formulaPointSlot, pointReference, replaceFormulaReference } from "./workbookFormulaPoint.js";

describe("worksheet references in formula drafts", () => {
  it("normalizes the ends of a drag and quotes sheet names that require it", () => {
    const bottom = { row: 4, column: 27 };
    const top = { row: 1, column: 1 };
    expect(pointReference(bottom, top)).toBe("B2:AB5");
    expect(pointReference(top, top, "Inventory")).toBe("Inventory!B2");
    expect(pointReference(top, bottom, "Q4's stock")).toBe("'Q4''s stock'!B2:AB5");
    expect(pointReference(top, top, "A1")).toBe("'A1'!B2");
  });

  it("allows pointing where a formula expects a reference and replaces just the selected reference", () => {
    expect(formulaPointSlot("=SUM(", 5, 5)).toEqual({ start: 5, end: 5 });
    expect(formulaPointSlot("=SUM( )", 6, 6)).toEqual({ start: 6, end: 6 });
    const source = "=SUM(B2:C3)+D4";
    const slot = formulaPointSlot(source, 5, 10);
    expect(replaceFormulaReference(source, slot, "Inventory!A2")).toEqual({
      value: "=SUM(Inventory!A2)+D4", start: 5, end: 17,
    });
    expect(formulaPointSlot("=B2", 3, 3, { start: 1, end: 3 })).toEqual({ start: 1, end: 3 });
    for (const [value, start, end] of [
      ["text=", 5, 5], ["=IF(A1=0,\"+", 11, 11], ["='May +", 7, 7],
      ["=Ledger[Q+", 10, 10], ["=SUM(A1)", 5, 6], ["=1% ", 4, 4], ["=2+", 1, 1],
    ]) {
      expect(formulaPointSlot(value, start, end)).toBeNull();
    }
  });

  it("cycles relative, absolute and mixed references while preserving the rest of the formula", () => {
    let value = "=SUM('Q4''s stock'!A2:B3)+1";
    for (const range of ["$A$2:$B$3", "A$2:B$3", "$A2:$B3", "A2:B3"]) {
      const next = cycleFormulaReference(value, 23, 23);
      expect(next.value).toBe("=SUM('Q4''s stock'!" + range + ")+1");
      value = next.value;
    }
    expect(cycleFormulaReference("=A$2+$B3", 2, 2)?.value).toBe("=$A2+$B3");
    expect(cycleFormulaReference("=A$2+$B3", 8, 8)?.value).toBe("=A$2+B3");
  });

  it("leaves strings, table references, function names and references outside the worksheet unchanged", () => {
    for (const [value, start, end] of [
      ['="A2"', 3, 3], ['=IF(A1,"B2', 10, 10], ["=Table1[A1]", 9, 9], ["=Table1[A1", 9, 9],
      ["=LOG10(A2)", 3, 3],
      ["=XFE1+1", 4, 4], ["=A1048577+1", 7, 7], ["='[Book.xlsx]Stock'!A1", 20, 20],
      ["=A1+B2", 1, 6],
    ]) {
      expect(cycleFormulaReference(value, start, end)).toBeNull();
    }
  });
});
