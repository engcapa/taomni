import { describe, expect, it } from "vitest";
import { calculatorReducer, initialCalculatorState } from "./calculatorState";
import { defaultOptions } from "./numbers";

const submit = { type: "submit", options: defaultOptions, decimalMark: "." } as const;

describe("calculator session", () => {
  it("keeps the pre-rounded answer through a continued calculation", () => {
    const input = calculatorReducer(initialCalculatorState(), {
      type: "edit", text: "1/3", selection: { start: 3, end: 3 },
    });
    const third = calculatorReducer(input, submit);
    expect(third.expression).toBe("0.333333333");
    const edited = calculatorReducer(third, {
      type: "insert", text: "×3", selection: third.selection,
    });
    expect(calculatorReducer(edited, submit).expression).toBe("1");
  });

  it("replaces only the selected input and restores input and history on undo", () => {
    const input = calculatorReducer(initialCalculatorState(), {
      type: "edit", text: "2+32", selection: { start: 2, end: 4 },
    });
    const edited = calculatorReducer(input, { type: "insert", selection: input.selection, text: "4" });
    expect(edited.expression).toBe("2+4");
    expect(edited.selection).toEqual({ start: 3, end: 3 });
    const evaluated = calculatorReducer(edited, submit);
    expect(evaluated.history).toHaveLength(1);
    const undone = calculatorReducer(evaluated, { type: "undo" });
    expect(undone.expression).toBe("2+4");
    expect(undone.history).toEqual([]);
    const original = calculatorReducer(undone, { type: "undo" });
    expect(original.expression).toBe("2+32");
  });

  it("shows a failed computation on the original expression and recovers at the same position", () => {
    const input = calculatorReducer(initialCalculatorState(), {
      type: "edit", text: "1/0", selection: { start: 2, end: 3 },
    });
    const failure = calculatorReducer(input, submit);
    expect(failure.error).toEqual({ code: "division-by-zero", position: 1 });
    expect(failure.selection).toEqual(input.selection);
    expect(failure.history).toEqual([]);
    const edited = calculatorReducer(failure, { type: "insert", selection: input.selection, text: "4" });
    expect(calculatorReducer(edited, submit).expression).toBe("0.25");
  });
});
