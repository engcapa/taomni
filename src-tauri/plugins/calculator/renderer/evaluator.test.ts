import { describe, expect, it } from "vitest";
import { evaluate, type EvaluationContext } from "./evaluator";
import { defaultOptions, type CalculatorOptions } from "./numbers";
import { checkedWord, digitIsEnabled, toggleBit } from "./programmer";

function calculate(input: string, options: Partial<CalculatorOptions> = {}, context?: EvaluationContext) {
  const result = evaluate(input, { ...defaultOptions, ...options }, context);
  if (!result.ok) throw new Error(JSON.stringify(result));
  return result;
}

describe("GNOME Calculator expressions", () => {
  it.each([
    ["2+3*4", "14"],
    ["0.1+0.2", "0.3"],
    ["2(3+4)", "14"],
    ["2^3^2", "512"],
    ["-2^2", "−4"],
    ["2^-3", "0.125"],
    ["π²", "9.869604401"],
    ["200 + 10%", "220"],
    ["200 − 10%", "180"],
    ["200+(10%)", "200.1"],
    ["200+2^3%", "200.08"],
    ["200*10%", "20"],
    ["2÷10%", "20"],
    ["sin 30", "0.5"],
    ["sin(30)^2", "0.25"],
    ["sin⁻¹(0.5)", "30"],
    ["sin(180)", "0"],
    ["cos(90)", "0"],
    ["sqrt(81)", "9"],
    ["(-8)^(1÷3)", "−2"],
    ["sqrt(-1)", "i"],
    ["log₂(8)", "3"],
    ["10 mod 3", "1"],
    ["-10 mod 3", "2"],
    ["0xFF+1", "256"],
    ["FF₁₆+101₂", "260"],
    ["5!", "120"],
    ["5.5!", "287.885277815"],
    ["5!!", "6.689502913×10¹⁹⁸"],
    ["|−3|", "3"],
    ["Re(2-5i)", "2"],
    ["Im(2-5i)", "−5"],
    ["conj(2-5i)", "2+5i"],
    ["(2+i)*(2-i)", "5"],
    ["arg(i)", "90"],
    ["i^2", "−1"],
    ["round(-1.5)", "−2"],
    ["1×10⁻¹⁰", "0"],
  ])("evaluates %s as %s", (input, output) => {
    expect(calculate(input).formatted).toBe(output);
  });

  it("uses the selected angle, decimal mark and display format", () => {
    expect(calculate("sin(π÷2)", { angle: "radians" }).formatted).toBe("1");
    expect(calculate("sin(100)", { angle: "gradians" }).formatted).toBe("1");
    expect(calculate("0,1+0,2", {}, { decimalMark: "," }).formatted).toBe("0,3");
    expect(calculate("1234", { group: true, places: 2, trailingZeros: true }, { decimalMark: "," }).formatted).toBe("1.234,00");
    expect(calculate("9999.95", { format: "scientific", places: 2 }).formatted).toBe("1×10⁴");
    expect(calculate("12000", { format: "engineering" }).formatted).toBe("12×10³");
  });

  it("retains exact session values and returns an assignment without mutating context", () => {
    const prior = calculate("1/3").value;
    const variables = new Map([["quantity", calculate("12").value]]);
    const report = calculate("total=quantity*3×_", {}, { variables, previous: prior });
    expect(report.assignment).toBe("total");
    expect(report.formatted).toBe("12");
    expect(calculate("rand×2", {}, { random: () => 0.5 }).formatted).toBe("1");
    expect(variables.has("total")).toBe(false);
  });

  it("reports input positions and domain failures", () => {
    expect(evaluate("1/0")).toEqual({ ok: false, code: "division-by-zero", position: 1 });
    expect(evaluate("0^0")).toMatchObject({ ok: false, code: "domain" });
    expect(evaluate("0b102")).toMatchObject({ ok: false, code: "digit" });
    expect(evaluate("200+10%+2")).toMatchObject({ ok: false, code: "syntax" });
    expect(evaluate("tan(90)")).toMatchObject({ ok: false, code: "domain" });
    expect(evaluate("5.5 mod 3")).toMatchObject({ ok: false, code: "domain" });
    expect(evaluate("1+(2@)")).toEqual({ ok: false, code: "syntax", position: 4 });
    expect(evaluate("mystery(3)")).toMatchObject({ ok: false, code: "unknown-function" });
    expect(evaluate("constructor")).toMatchObject({ ok: false, code: "unknown-variable" });
    expect(evaluate("(".repeat(65) + "1" + ")".repeat(65))).toMatchObject({ ok: false, code: "range" });
  });
});

describe("programming mode", () => {
  const programming = { mode: "programming" as const };

  it("converts exact integers across bases and keeps fractional radix input", () => {
    expect(calculate("FF", { ...programming, base: 16 }).value.re.toFixed()).toBe("255");
    expect(calculate("FF.F", { ...programming, base: 16 }).value.re.toFixed()).toBe("255.9375");
    expect(calculate("255₁₀", { ...programming, base: 2 }).formatted).toBe("11111111");
    expect(calculate("255₁₀", { ...programming, base: 8 }).formatted).toBe("377");
    expect(calculate("10²", { ...programming, base: 2 }).formatted).toBe("100");
    expect(digitIsEnabled("F", 16)).toBe(true);
    expect(digitIsEnabled("8", 8)).toBe(false);
  });

  it("keeps 64-bit operations exact and bounds an 8-bit word", () => {
    expect(calculate("NOT 0", programming).formatted).toBe("1.844674407×10¹⁹");
    expect(calculate("NOT 0", { ...programming, base: 16 }).formatted).toBe("FFFFFFFFFFFFFFFF");
    expect(calculate("5 XOR 3", programming).formatted).toBe("6");
    expect(calculate("NOT 0", { ...programming, wordSize: 8 }).formatted).toBe("255");
    expect(calculate("128 << 1", { ...programming, wordSize: 8 }).formatted).toBe("0");
    expect(calculate("130 >> 1", { ...programming, wordSize: 8 }).formatted).toBe("65");
    expect(evaluate("256 AND 1", { ...defaultOptions, ...programming, wordSize: 8 })).toMatchObject({ ok: false, code: "overflow" });
    expect(evaluate("NOT -1", { ...defaultOptions, ...programming, wordSize: 8 })).toMatchObject({ ok: false, code: "domain" });
    expect(checkedWord(calculate("-128").value.re, 8)).toBe(128n);
    expect(toggleBit(calculate("1").value.re, 63, 64).toFixed()).toBe("9223372036854775809");
  });
});
