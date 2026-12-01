import type { Decimal } from "decimal.js";
import { CalculationError } from "./calculationError";
import {
  argument, exponential, imaginary, magnitude, minus, naturalLog, negate, over, plus,
  power, real, realPart, root, times, type Value,
} from "./complex";
import { factorial } from "./factorial";
import { CalcDecimal, fromRadians, PI, toRadians, type AngleUnit } from "./numbers";
import { complement } from "./programmer";
import type { CalculatorOptions } from "./numbers";

function scaledAngle(value: Value, angle: AngleUnit, inverse = false): Value {
  const convert = inverse ? fromRadians : toRadians;
  return { re: convert(value.re, angle), im: convert(value.im, angle) };
}

function sine(value: Value): Value {
  return { re: value.re.sin().times(value.im.cosh()), im: value.re.cos().times(value.im.sinh()) };
}

function cosine(value: Value): Value {
  return { re: value.re.cos().times(value.im.cosh()), im: value.re.sin().times(value.im.sinh()).negated() };
}

function inverseSine(value: Value): Value {
  if (value.im.isZero() && value.re.abs().lte(1)) return real(value.re.asin());
  const inside = plus(times(imaginary, value), root(minus(real(1), times(value, value))));
  return times(negate(imaginary), naturalLog(inside));
}

function inverseTangent(value: Value): Value {
  if (value.im.isZero()) return real(value.re.atan());
  const imaginaryValue = times(imaginary, value);
  return over(
    times(imaginary, minus(naturalLog(minus(real(1), imaginaryValue)), naturalLog(plus(real(1), imaginaryValue)))),
    real(2),
  );
}

function trig(name: string, value: Value, angle: AngleUnit): Value {
  if (value.im.isZero() && (name === "sin" || name === "cos" || name === "tan")) {
    const quarterTurn = angle === "degrees" ? 90 : angle === "gradians" ? 100 : PI.div(2);
    const quarters = value.re.div(quarterTurn);
    if (quarters.isInteger()) {
      const axis = quarters.mod(4).toNumber();
      if (name === "sin") return real([0, 1, 0, -1][axis]);
      if (name === "cos") return real([1, 0, -1, 0][axis]);
      if (axis % 2 === 1) throw new CalculationError("domain");
      return real(0);
    }
  }
  switch (name) {
    case "sin": return sine(scaledAngle(value, angle));
    case "cos": return cosine(scaledAngle(value, angle));
    case "tan": {
      const radians = scaledAngle(value, angle);
      if (radians.im.isZero() && radians.re.cos().abs().lt("1e-70")) throw new CalculationError("domain");
      return over(sine(radians), cosine(radians));
    }
    case "asin": return scaledAngle(inverseSine(value), angle, true);
    case "acos": return scaledAngle(minus(real(PI.div(2)), inverseSine(value)), angle, true);
    default: return scaledAngle(inverseTangent(value), angle, true);
  }
}

function hyperbolic(name: string, value: Value): Value {
  if (name === "asinh") return naturalLog(plus(value, root(plus(times(value, value), real(1)))));
  if (name === "acosh") return naturalLog(plus(value, times(root(plus(value, real(1))), root(minus(value, real(1))))));
  if (name === "atanh") return over(minus(naturalLog(plus(real(1), value)), naturalLog(minus(real(1), value))), real(2));
  const forward = exponential(value);
  const backward = exponential(negate(value));
  if (name === "sinh") return over(minus(forward, backward), real(2));
  if (name === "cosh") return over(plus(forward, backward), real(2));
  return over(minus(forward, backward), plus(forward, backward));
}

const integerFunctions: Record<string, (x: Decimal) => Decimal> = {
  floor: (x) => x.floor(),
  ceil: (x) => x.ceil(),
  round: (x) => x.round(),
  int: (x) => x.trunc(),
  frac: (x) => x.minus(x.trunc()),
  sgn: (x) => new CalcDecimal(x.isZero() ? 0 : x.isNegative() ? -1 : 1),
  factorial,
};

const trigonometricNames = ["sin", "cos", "tan", "asin", "acos", "atan"];
const hyperbolicNames = ["sinh", "cosh", "tanh", "asinh", "acosh", "atanh"];
const otherNames = ["abs", "sqrt", "cbrt", "exp", "ln", "log", "re", "im", "conj", "arg", "not", "ones", "twos"];
const names = [...Object.keys(integerFunctions), ...trigonometricNames, ...hyperbolicNames, ...otherNames];

export function isFunction(name: string): boolean {
  return names.includes(name) || /^log[0-9]+$/.test(name);
}

export function applyFunction(name: string, value: Value, options: CalculatorOptions): Value {
  if (Object.hasOwn(integerFunctions, name)) return real(integerFunctions[name](realPart(value)));
  if (trigonometricNames.includes(name)) return trig(name, value, options.angle);
  if (hyperbolicNames.includes(name)) return hyperbolic(name, value);
  if (name.startsWith("log")) {
    const base = name === "log" ? 10 : Number(name.slice(3));
    if (!Number.isSafeInteger(base) || base < 2) throw new CalculationError("domain");
    return over(naturalLog(value), real(new CalcDecimal(base).ln()));
  }
  switch (name) {
    case "abs": return real(magnitude(value));
    case "sqrt": return root(value);
    case "cbrt": return power(value, real(new CalcDecimal(1).div(3)));
    case "exp": return exponential(value);
    case "ln": return naturalLog(value);
    case "re": return real(value.re);
    case "im": return real(value.im);
    case "conj": return { re: value.re, im: value.im.negated() };
    case "arg": return real(fromRadians(argument(value), options.angle));
    case "not":
    case "ones":
    case "twos": {
      const part = realPart(value);
      if (part.isNegative() && !part.isZero()) throw new CalculationError("domain");
      return real(complement(part, options.wordSize, name === "twos"));
    }
    default: throw new CalculationError("unknown-function");
  }
}
