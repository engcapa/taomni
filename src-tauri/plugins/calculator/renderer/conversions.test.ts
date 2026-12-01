import { describe, expect, it } from "vitest";
import { convertUnits, unitGroups } from "./conversions";
import { evaluate } from "./evaluator";
import { CalcDecimal, PI } from "./numbers";

describe("physical units", () => {
  it("converts across all ten categories and distinguishes SI and IEC units", () => {
    const one = new CalcDecimal(1);
    expect(unitGroups).toHaveLength(10);
    expect(convertUnits(one, "radian", "degree").eq(new CalcDecimal(180).div(PI))).toBe(true);
    expect(convertUnits(one, "inch", "centimeter").toFixed()).toBe("2.54");
    expect(convertUnits(one, "meters-second", "kilometers-hour").toFixed()).toBe("3.6");
    expect(convertUnits(one, "square-foot", "square-centimeter").toFixed()).toBe("929.0304");
    expect(convertUnits(one, "cubic-meter", "litre").toFixed()).toBe("1000");
    expect(convertUnits(one, "pound", "gram").toFixed()).toBe("453.59237");
    expect(convertUnits(one, "week", "day").toFixed()).toBe("7");
    expect(convertUnits(one, "gigahertz", "megahertz").toFixed()).toBe("1000");
    expect(convertUnits(one, "celsius", "kelvin").toFixed()).toBe("274.15");
    expect(convertUnits(one, "KiB", "kB").toFixed()).toBe("1.024");
    expect(convertUnits(one, "kB", "kb").toFixed()).toBe("8");
  });

  it("keeps the temperature origin and inverse operation exact", () => {
    expect(convertUnits(new CalcDecimal(0), "celsius", "fahrenheit").toFixed()).toBe("32");
    expect(convertUnits(new CalcDecimal(32), "fahrenheit", "celsius").isZero()).toBe(true);
    expect(convertUnits(new CalcDecimal(-40), "celsius", "fahrenheit").toFixed()).toBe("-40");
    expect(() => convertUnits(new CalcDecimal(1), "year", "meter")).toThrow("incompatible-units");
  });

  it("applies the same calculation to a keyboard conversion", () => {
    expect(evaluate("180 degrees in radians")).toMatchObject({ ok: true, formatted: "3.141592654" });
    expect(evaluate("25+75 cm in m")).toMatchObject({ ok: true, formatted: "1" });
    expect(evaluate("1 pt in L")).toMatchObject({ ok: true, formatted: "0.4731765" });
    expect(evaluate("0 °C in °F")).toMatchObject({ ok: true, formatted: "32" });
    expect(evaluate("2 km in h")).toMatchObject({ ok: false, code: "incompatible-units" });
  });
});
