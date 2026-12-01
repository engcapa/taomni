import { describe, expect, it } from "vitest";
import { calculateFinancial, FinancialInputError, type FinancialFunction } from "./finance";
import { CalcDecimal } from "./numbers";

function answer(id: FinancialFunction, input: Record<string, string | number>) {
  return calculateFinancial(id, new Map(Object.entries(input).map(([name, value]) => [name, new CalcDecimal(value)])));
}

describe("financial functions", () => {
  it.each([
    ["ctrm", { rate: "0.05", future: 1102.5, present: 1000 }, "2.000000"],
    ["ddb", { cost: 1000, life: 10, period: 2 }, "160.000000"],
    ["fv", { payment: 100, rate: "0.05", periods: 2 }, "205.000000"],
    ["gpm", { cost: 75, margin: "0.25" }, "100.000000"],
    ["pmt", { principal: 1000, rate: "0.05", periods: 12 }, "112.825410"],
    ["pv", { payment: 100, rate: "0.05", periods: 2 }, "185.941043"],
    ["rate", { future: 1102.5, present: 1000, periods: 2 }, "0.050000"],
    ["sln", { cost: 1000, salvage: 100, life: 10 }, "90.000000"],
    ["syd", { cost: 1000, salvage: 100, life: 5, period: 2 }, "240.000000"],
    ["term", { payment: 100, future: 205, rate: "0.05" }, "2.000000"],
  ] as const)("calculates %s with end-of-period cash flows", (id, input, expected) => {
    expect(answer(id, input).toFixed(6)).toBe(expected);
  });

  it("keeps signs and handles the zero-interest limit", () => {
    expect(answer("pmt", { principal: -120, rate: 0, periods: 12 }).toFixed()).toBe("-10");
    expect(answer("fv", { payment: -10, rate: 0, periods: 12 }).toFixed()).toBe("-120");
    expect(answer("pv", { payment: 10, rate: 0, periods: 12 }).toFixed()).toBe("120");
    expect(answer("term", { payment: 10, future: 120, rate: 0 }).toFixed()).toBe("12");
  });

  it("returns the field responsible for an invalid input", () => {
    expect(() => answer("gpm", { cost: 75, margin: 1 })).toThrow(FinancialInputError);
    try {
      answer("syd", { cost: 1000, salvage: 100, life: 5, period: 7 });
      throw new Error("Expected the period to be rejected");
    } catch (error) {
      expect(error).toMatchObject({ field: "period" });
    }
  });
});
