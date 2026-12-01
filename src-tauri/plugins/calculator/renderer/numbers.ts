import { Decimal } from "decimal.js";
import { CalculationError } from "./calculationError";

export const CalcDecimal = Decimal.clone({
  precision: 80,
  rounding: Decimal.ROUND_HALF_UP,
  modulo: Decimal.EUCLID,
  minE: -10000,
  maxE: 10000,
});

export const ZERO = new CalcDecimal(0);
export const ONE = new CalcDecimal(1);
export const PI = CalcDecimal.acos(-1);

export type Base = 2 | 8 | 10 | 16;
export type WordSize = 8 | 16 | 32 | 64;
export type AngleUnit = "degrees" | "radians" | "gradians";
export type NumberFormat = "automatic" | "fixed" | "scientific" | "engineering";
export type CalculatorMode = "basic" | "advanced" | "financial" | "programming" | "keyboard";

export interface CalculatorOptions {
  mode: CalculatorMode;
  base: Base;
  wordSize: WordSize;
  angle: AngleUnit;
  format: NumberFormat;
  places: number;
  group: boolean;
  trailingZeros: boolean;
}

export const defaultOptions: Readonly<CalculatorOptions> = Object.freeze({
  mode: "basic",
  base: 10,
  wordSize: 64,
  angle: "degrees",
  format: "automatic",
  places: 9,
  group: false,
  trailingZeros: false,
});

const superscript = "⁰¹²³⁴⁵⁶⁷⁸⁹";

export function exponentText(exponent: number) {
  return String(exponent).replace(/[-0-9]/g, (char) => char === "-" ? "⁻" : superscript[Number(char)]);
}

export function toRadians(value: Decimal, angle: AngleUnit): Decimal {
  return angle === "radians" ? value : value.times(PI).div(angle === "degrees" ? 180 : 200);
}

export function fromRadians(value: Decimal, angle: AngleUnit): Decimal {
  return angle === "radians" ? value : value.times(angle === "degrees" ? 180 : 200).div(PI);
}

function scientificPlaces(value: Decimal, options: CalculatorOptions): number | null {
  if (options.format === "fixed") return null;
  if (options.format === "scientific") return value.e;
  if (options.format === "engineering") return Math.floor(value.e / 3) * 3;
  if (value.e >= 12) return value.e;
  return null;
}

export function formatDecimal(value: Decimal, options: CalculatorOptions, decimalMark = "."): string {
  if (!value.isFinite()) throw new CalculationError("range");
  let exponent = scientificPlaces(value, options);
  const mantissa = exponent === null ? value : value.div(new CalcDecimal(10).pow(exponent));
  let rounded = mantissa.toDecimalPlaces(options.places);
  if (exponent !== null) {
    const span = options.format === "engineering" ? 3 : 1;
    const limit = new CalcDecimal(10).pow(span);
    if (rounded.abs().gte(limit)) {
      exponent += span;
      rounded = rounded.div(limit);
    }
  }
  const digits = (rounded.isZero() ? ZERO : rounded).toFixed(options.places);
  const [integer, fraction] = digits.split(".");
  const whole = options.group && exponent === null
    ? integer.replace(/\B(?=(\d{3})+(?!\d))/g, decimalMark === "," ? "." : ",")
    : integer;
  const remainder = options.trailingZeros ? fraction : fraction?.replace(/0+$/, "");
  const abbreviation = remainder ? whole + decimalMark + remainder : whole;
  return abbreviation.replace("-", "−") + (exponent === null || exponent === 0 ? "" : `×10${exponentText(exponent)}`);
}
