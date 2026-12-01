import type { Decimal } from "decimal.js";
import { CalculationError } from "./calculationError";
import { CalcDecimal, formatDecimal, ONE, ZERO, type CalculatorOptions } from "./numbers";

export interface Value {
  re: Decimal;
  im: Decimal;
}

export function real(number: Decimal | string | number): Value {
  return { re: new CalcDecimal(number), im: ZERO };
}

export const imaginary: Value = { re: ZERO, im: ONE };

export function realPart(value: Value, position = 0): Decimal {
  if (!value.im.isZero()) throw new CalculationError("domain", position);
  return value.re;
}

export function plus(a: Value, b: Value): Value {
  return { re: a.re.plus(b.re), im: a.im.plus(b.im) };
}

export function minus(a: Value, b: Value): Value {
  return { re: a.re.minus(b.re), im: a.im.minus(b.im) };
}

export function negate(value: Value): Value {
  return { re: value.re.negated(), im: value.im.negated() };
}

export function times(a: Value, b: Value): Value {
  if (a.im.isZero() && b.im.isZero()) return real(a.re.times(b.re));
  return {
    re: a.re.times(b.re).minus(a.im.times(b.im)),
    im: a.re.times(b.im).plus(a.im.times(b.re)),
  };
}

export function over(a: Value, b: Value): Value {
  if (b.re.isZero() && b.im.isZero()) throw new CalculationError("division-by-zero");
  if (b.im.isZero()) return { re: a.re.div(b.re), im: a.im.div(b.re) };
  const divisor = b.re.times(b.re).plus(b.im.times(b.im));
  return {
    re: a.re.times(b.re).plus(a.im.times(b.im)).div(divisor),
    im: a.im.times(b.re).minus(a.re.times(b.im)).div(divisor),
  };
}

export function magnitude(value: Value): Decimal {
  return value.im.isZero() ? value.re.abs() : CalcDecimal.hypot(value.re, value.im);
}

export function argument(value: Value): Decimal {
  return CalcDecimal.atan2(value.im.isZero() ? ZERO : value.im, value.re);
}

export function root(value: Value): Value {
  if (value.im.isZero()) {
    return value.re.isNegative() ? { re: ZERO, im: value.re.abs().sqrt() } : real(value.re.sqrt());
  }
  const radius = magnitude(value);
  const stable = radius.plus(value.re.abs()).div(2).sqrt();
  if (value.re.isNegative()) {
    const imag = value.im.isNegative() ? stable.negated() : stable;
    return { re: value.im.div(imag.times(2)), im: imag };
  }
  return { re: stable, im: value.im.div(stable.times(2)) };
}

export function exponential(value: Value): Value {
  const scale = value.re.exp();
  if (value.im.isZero()) return real(scale);
  return { re: scale.times(value.im.cos()), im: scale.times(value.im.sin()) };
}

export function naturalLog(value: Value): Value {
  if (value.re.isZero() && value.im.isZero()) throw new CalculationError("domain");
  return { re: magnitude(value).ln(), im: argument(value) };
}

export function power(base: Value, exponent: Value): Value {
  if (exponent.im.isZero()) {
    const value = exponent.re;
    if (value.isZero()) {
      if (base.re.isZero() && base.im.isZero()) throw new CalculationError("domain");
      return real(ONE);
    }
    if (base.re.isZero() && base.im.isZero()) {
      if (value.isNegative()) throw new CalculationError("division-by-zero");
      return real(ZERO);
    }
    if (base.im.isZero()) {
      if (!base.re.isNegative() || value.isInteger()) return real(base.re.pow(value));
      const reciprocal = ONE.div(value);
      const degree = reciprocal.round();
      if (!degree.isZero() && reciprocal.minus(degree).abs().lt("1e-68") && degree.mod(2).eq(1)) {
        return real(base.re.abs().pow(ONE.div(degree)).negated());
      }
    }
  }
  const result = exponential(times(exponent, naturalLog(base)));
  const noise = magnitude(result).times("1e-70");
  return {
    re: result.re.abs().lt(noise) ? ZERO : result.re,
    im: result.im.abs().lt(noise) ? ZERO : result.im,
  };
}

export function formatValue(value: Value, options: CalculatorOptions, decimalMark = "."): string {
  const format = (part: Decimal) => formatDecimal(part, options, decimalMark);
  if (value.im.isZero()) return format(value.re);
  const sign = value.im.isNegative() ? "−" : value.re.isZero() ? "" : "+";
  const factor = value.im.abs().eq(1) ? "" : format(value.im.abs());
  return (value.re.isZero() ? "" : format(value.re)) + sign + factor + "i";
}
