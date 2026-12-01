import type { Decimal } from "decimal.js";
import { CalculationError } from "./calculationError";
import { CalcDecimal, type Base, type WordSize } from "./numbers";

const digitValues = "0123456789ABCDEF";

export function parseRadixNumber(literal: string, base: Base, position: number): Decimal {
  if (base === 10) return new CalcDecimal(literal);
  if (!/^(?:[0-9a-f]+(?:\.[0-9a-f]*)?|\.[0-9a-f]+)$/i.test(literal)) {
    throw new CalculationError("digit", position);
  }
  const [whole, fraction = ""] = literal.toUpperCase().split(".");
  let value = 0n;
  for (const char of whole + fraction) {
    const digit = digitValues.indexOf(char);
    if (digit < 0 || digit >= base) throw new CalculationError("digit", position);
    value = value * BigInt(base) + BigInt(digit);
  }
  return new CalcDecimal(value.toString()).div(new CalcDecimal(base).pow(fraction.length));
}

export function formatRadix(value: Decimal, base: Base, places: number): string {
  const magnitude = value.abs();
  const integer = magnitude.trunc();
  const whole = BigInt(integer.toFixed(0)).toString(base).toUpperCase();
  let remainder = magnitude.minus(integer);
  let fraction = "";
  for (let index = 0; index < places && !remainder.isZero(); index++) {
    const scaled = remainder.times(base);
    const digit = scaled.trunc();
    fraction += digitValues[digit.toNumber()];
    remainder = scaled.minus(digit);
  }
  return (value.isNegative() && !value.isZero() ? "−" : "") + whole + (fraction ? "." + fraction : "");
}

export function checkedWord(value: Decimal, wordSize: WordSize): bigint {
  if (!value.isInteger()) throw new CalculationError("domain");
  if (value.abs().gte(new CalcDecimal(2).pow(wordSize))) throw new CalculationError("overflow");
  const integer = BigInt(value.toFixed(0));
  const signedMinimum = -(1n << BigInt(wordSize - 1));
  if (integer < signedMinimum) throw new CalculationError("overflow");
  return BigInt.asUintN(wordSize, integer);
}

export function digitIsEnabled(digit: string, base: Base): boolean {
  const index = digitValues.indexOf(digit);
  return index >= 0 && index < base;
}

export type BitOperator = "and" | "or" | "xor" | "<<" | ">>";

export function bitOperation(operator: BitOperator, left: Decimal, right: Decimal, wordSize: WordSize): Decimal {
  const a = checkedWord(left, wordSize);
  let result: bigint;
  if (operator === "<<" || operator === ">>") {
    if (!right.isInteger() || right.isNegative() || right.gte(wordSize)) throw new CalculationError("range");
    const count = BigInt(right.toFixed(0));
    result = operator === "<<" ? a << count : a >> count;
  } else {
    const b = checkedWord(right, wordSize);
    switch (operator) {
      case "and": result = a & b; break;
      case "or": result = a | b; break;
      case "xor": result = a ^ b; break;
    }
  }
  return wordValue(result, wordSize);
}

export function complement(value: Decimal, wordSize: WordSize, twos: boolean): Decimal {
  const word = checkedWord(value, wordSize);
  return wordValue(twos ? -word : ~word, wordSize);
}

export function wordValue(value: bigint, wordSize: WordSize): Decimal {
  return new CalcDecimal(BigInt.asUintN(wordSize, value).toString());
}

export function toggleBit(value: Decimal, bit: number, wordSize: WordSize): Decimal {
  if (!Number.isInteger(bit) || bit < 0 || bit >= wordSize) throw new CalculationError("range");
  return wordValue(checkedWord(value, wordSize) ^ (1n << BigInt(bit)), wordSize);
}
