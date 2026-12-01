import { CalculationError } from "./calculationError";

export interface Token {
  type: "number" | "name" | "symbol" | "end";
  text: string;
  position: number;
}

const numberPattern = /^(?:0[xob][a-z0-9.]*(?![\p{L}\d])|[0-9a-f]+(?:\.[0-9a-f]+)?[₀₁₂₃₄₅₆₇₈₉]+|(?:\d+(?:\.\d*)?|\.\d+))/iu;
const hexNumber = /^(?:[0-9a-f]+(?:\.[0-9a-f]*)?|\.[0-9a-f]+)(?![\p{L}\d_])/iu;
const namePattern = /^(?:[$_\p{L}][_\p{L}]*)(?:[₀₁₂₃₄₅₆₇₈₉]+|⁻¹)?/u;
const symbols: Record<string, string> = { "−": "-", "×": "*", "÷": "/", "√": "sqrt", "∛": "cbrt", "≪": "<<", "≫": ">>" };
const superDigits = "⁰¹²³⁴⁵⁶⁷⁸⁹";
const subDigits = "₀₁₂₃₄₅₆₇₈₉";
const wordOperators = ["and", "or", "xor", "mod"];
const whitespace = /^\s+/u;

export function exponentDigits(text: string): string {
  return Array.from(text, (char) => char === "⁻" ? "-" : char === "⁺" ? "+" : String(superDigits.indexOf(char))).join("");
}

export function numericParts(text: string): { literal: string; radix: number | null } {
  const prefix = /^0([xob])/i.exec(text);
  if (prefix) {
    const radix = { x: 16, o: 8, b: 2 }[prefix[1].toLowerCase()]!;
    return { literal: text.slice(2), radix };
  }
  const suffix = /[₀₁₂₃₄₅₆₇₈₉]+$/.exec(text);
  if (!suffix) return { literal: text, radix: null };
  const radix = Number(Array.from(suffix[0], (char) => String(subDigits.indexOf(char))).join(""));
  return { literal: text.slice(0, suffix.index), radix };
}

function nameText(text: string): string {
  if (text.endsWith("⁻¹")) return "a" + text.slice(0, -2).toLowerCase();
  return text.replace(/[₀₁₂₃₄₅₆₇₈₉]/g, (char) => String(subDigits.indexOf(char)));
}

export function tokenize(expression: string, radix: number, decimalMark: string): Token[] {
  if (expression.length > 2048) throw new CalculationError("range");
  const source = decimalMark === "," ? expression.replace(/,(?=\d)/g, ".") : expression;
  const tokens: Token[] = [];
  for (let position = 0; position < source.length;) {
    const rest = source.slice(position);
    const gap = whitespace.exec(rest);
    if (gap) {
      position += gap[0].length;
      continue;
    }
    const number = numberPattern.exec(rest)?.[0] ?? "";
    const hexadecimal = radix === 16 && !/^0[xob]/i.test(number) ? hexNumber.exec(rest)?.[0] ?? "" : "";
    const literal = hexadecimal.length > number.length ? hexadecimal : number;
    if (literal) {
      tokens.push({ type: "number", text: literal, position });
      position += literal.length;
      continue;
    }
    const identifier = namePattern.exec(rest)?.[0];
    if (identifier) {
      const name = nameText(identifier);
      const lower = name.toLowerCase();
      tokens.push(wordOperators.includes(lower)
        ? { type: "symbol", text: lower, position }
        : { type: "name", text: name, position });
      position += identifier.length;
      continue;
    }
    const exponent = /^[⁻⁺]?[⁰¹²³⁴⁵⁶⁷⁸⁹]+/.exec(rest)?.[0];
    if (exponent) {
      tokens.push({ type: "symbol", text: "^", position });
      if (/^[⁻⁺]/.test(exponent)) {
        tokens.push({ type: "symbol", text: exponent[0] === "⁻" ? "-" : "+", position });
      }
      tokens.push({ type: "number", text: exponentDigits(exponent).replace(/^[-+]/, "") + "₁₀", position });
      position += exponent.length;
      continue;
    }
    const pair = rest.slice(0, 2);
    if (["<<", ">>", "**"].includes(pair)) {
      tokens.push({ type: "symbol", text: pair === "**" ? "^" : pair, position });
      position += 2;
      continue;
    }
    const char = rest[0];
    if (!Object.hasOwn(symbols, char) && !"+-*/^()%!=|".includes(char)) throw new CalculationError("syntax", position);
    tokens.push({ type: char === "√" || char === "∛" ? "name" : "symbol", text: symbols[char] ?? char, position });
    position += 1;
  }
  return [...tokens, { type: "end", text: "", position: source.length }];
}
