import { CalculationError, type CalculationErrorCode } from "./calculationError";
import { conversionExpression, convertUnits } from "./conversions";
import {
  formatValue, imaginary, minus, negate, over, plus, power, real, realPart, times, type Value,
} from "./complex";
import { numericParts, tokenize, type Token } from "./expressionTokens";
import { CalcDecimal, defaultOptions, PI, type CalculatorOptions } from "./numbers";
import { bitOperation, formatRadix, parseRadixNumber, type BitOperator } from "./programmer";
import { applyFunction, isFunction } from "./scientific";

export interface EvaluationContext {
  variables?: ReadonlyMap<string, Value>;
  previous?: Value;
  decimalMark?: string;
  random?: () => number;
}

export type Evaluation =
  | { ok: true; value: Value; formatted: string; assignment?: string }
  | { ok: false; code: CalculationErrorCode; position: number };

const constants = new Map<string, Value>([
  ["π", real(PI)], ["pi", real(PI)], ["τ", real(PI.times(2))],
  ["e", real(CalcDecimal.exp(1))], ["i", imaginary],
]);

const binding = {
  or: 10, xor: 15, and: 20, "<<": 25, ">>": 25,
  "+": 30, "-": 30, "*": 40, "/": 40, mod: 40, "%": 45, "^": 60, "!": 70,
} as const;
type Operator = keyof typeof binding;
const implicitBinding = 41;
const prefixBinding = 50;
const maxNesting = 64;

type Operand = { value: Value; literal?: boolean; relativePercent?: boolean };

function operation(operator: Operator, left: Operand, right: Operand, options: CalculatorOptions): Operand {
  const a = left.value;
  const b = right.value;
  switch (operator) {
    case "+": return { value: plus(a, right.relativePercent ? times(a, b) : b) };
    case "-": return { value: minus(a, right.relativePercent ? times(a, b) : b) };
    case "*": return { value: times(a, b) };
    case "/": return { value: over(a, b) };
    case "^": return { value: power(a, b) };
    case "mod": {
      const x = realPart(a);
      const y = realPart(b);
      if (y.isZero()) throw new CalculationError("division-by-zero");
      if (!x.isInteger() || !y.isInteger()) throw new CalculationError("domain");
      return { value: real(x.mod(y)) };
    }
    default: {
      const x = realPart(a);
      const y = realPart(b);
      if (["and", "or", "xor"].includes(operator) && (x.lt(0) || y.lt(0))) throw new CalculationError("domain");
      return { value: real(bitOperation(operator as BitOperator, x, y, options.wordSize)) };
    }
  }
}

class Parser {
  private index = 0;

  constructor(
    private readonly tokens: Token[],
    private readonly options: CalculatorOptions,
    private readonly context: EvaluationContext,
  ) {}

  read(): { value: Value; assignment?: string } {
    let assignment: string | undefined;
    if (this.peek().type === "name" && this.tokens[1]?.text === "=") {
      const identifier = this.pop();
      if (!/^[\p{L}]+$/u.test(identifier.text) || constants.has(identifier.text.toLowerCase())
        || ["ans", "rand"].includes(identifier.text.toLowerCase()) || isFunction(identifier.text.toLowerCase())) {
        throw new CalculationError("syntax", identifier.position);
      }
      assignment = identifier.text;
      this.pop();
    }
    const result = this.expression(0, 0).value;
    const tail = this.peek();
    if (tail.type !== "end") throw new CalculationError("syntax", tail.position);
    return { value: result, ...(assignment && { assignment }) };
  }

  private peek(): Token {
    return this.tokens[this.index];
  }

  private pop(): Token {
    const token = this.peek();
    if (token.type !== "end") this.index += 1;
    return token;
  }

  private require(text: string) {
    const token = this.pop();
    if (token.text !== text) throw new CalculationError("syntax", token.position);
  }

  private expression(minimum: number, nesting: number): Operand {
    if (nesting > maxNesting) throw new CalculationError("range", this.peek().position);
    let left = this.prefix(nesting + 1);
    for (;;) {
      const token = this.peek();
      const operator = Object.hasOwn(binding, token.text) ? token.text as Operator : undefined;
      const implicit = !operator && (token.type === "name" || token.text === "(");
      const precedence = implicit ? implicitBinding : operator ? binding[operator] : 0;
      if ((!operator && !implicit) || precedence < minimum) return left;
      try {
        if (!implicit) this.pop();
        if (operator === "!") {
          left = { value: applyFunction("factorial", left.value, this.options) };
        } else if (operator === "%") {
          left = { value: over(left.value, real(100)), relativePercent: left.literal };
        } else {
          if ((operator === "+" || operator === "-") && this.peek().type === "number"
            && this.tokens[this.index + 1]?.text === "%" && !["", ")", "|"].includes(this.tokens[this.index + 2]?.text)) {
            throw new CalculationError("syntax", this.tokens[this.index + 2].position);
          }
          const right = this.expression(precedence + (operator === "^" ? 0 : 1), nesting + 1);
          left = operation(operator ?? "*", left, right, this.options);
        }
      } catch (error) {
        if (error instanceof CalculationError && error.position === 0) throw new CalculationError(error.code, token.position);
        throw error;
      }
    }
  }

  private prefix(nesting: number): Operand {
    const token = this.pop();
    if (token.type === "number") {
      const { literal, radix } = numericParts(token.text);
      const base = radix ?? (this.options.mode === "programming" ? this.options.base : 10);
      if (base !== 2 && base !== 8 && base !== 10 && base !== 16) throw new CalculationError("digit", token.position);
      try {
        return { value: real(parseRadixNumber(literal, base, token.position)), literal: true };
      } catch (error) {
        if (error instanceof CalculationError) throw error;
        throw new CalculationError("digit", token.position);
      }
    }
    if (token.text === "+" || token.text === "-") {
      const { value } = this.expression(prefixBinding, nesting);
      return { value: token.text === "-" ? negate(value) : value };
    }
    if (token.text === "(" || token.text === "|") {
      const { value } = this.expression(0, nesting);
      this.require(token.text === "(" ? ")" : "|");
      return { value: token.text === "|" ? applyFunction("abs", value, this.options) : value };
    }
    if (token.type !== "name") throw new CalculationError("syntax", token.position);
    const name = token.text.toLowerCase();
    if (isFunction(name)) {
      try {
        let value: Value;
        if (this.peek().text === "(") {
          this.pop();
          value = this.expression(0, nesting).value;
          this.require(")");
        } else {
          value = this.expression(binding["^"] + 1, nesting).value;
        }
        return { value: applyFunction(name, value, this.options) };
      } catch (error) {
        if (error instanceof CalculationError && error.position === 0) throw new CalculationError(error.code, token.position);
        throw error;
      }
    }
    if (name === "rand") return { value: real((this.context.random ?? Math.random)()) };
    const value = name === "_" || name === "ans" ? this.context.previous : constants.get(name) ?? this.context.variables?.get(token.text);
    if (value) return { value };
    throw new CalculationError(this.peek().text === "(" ? "unknown-function" : "unknown-variable", token.position);
  }
}

export function display(value: Value, options: CalculatorOptions, decimalMark = "."): string {
  if (!value.re.isFinite() || !value.im.isFinite()) throw new CalculationError("range");
  if (options.mode === "programming" && options.base !== 10 && value.im.isZero()) {
    return formatRadix(value.re, options.base, options.places).replace(".", decimalMark);
  }
  return formatValue(value, options, decimalMark);
}

export function evaluate(
  expression: string,
  options: CalculatorOptions = defaultOptions,
  context: EvaluationContext = {},
): Evaluation {
  if (!expression.trim()) return { ok: false, code: "empty", position: 0 };
  try {
    const conversion = conversionExpression(expression);
    const tokens = tokenize(conversion?.expression ?? expression, options.mode === "programming" ? options.base : 10, context.decimalMark ?? ".");
    const parsed = new Parser(tokens, options, context).read();
    const result = conversion
      ? { ...parsed, value: real(convertUnits(realPart(parsed.value), conversion.from, conversion.to)) }
      : parsed;
    return { ok: true, ...result, formatted: display(result.value, options, context.decimalMark) };
  } catch (error) {
    if (error instanceof CalculationError) return { ok: false, code: error.code, position: error.position };
    if (error instanceof Error && error.message.startsWith("[DecimalError]")) return { ok: false, code: "range", position: 0 };
    throw error;
  }
}
