import type { Decimal } from "decimal.js";
import { CalculationError } from "./calculationError";
import { CalcDecimal, ONE, PI } from "./numbers";

const terms = 34;
let coefficients: readonly Decimal[] | undefined;

function factorialCoefficients(): readonly Decimal[] {
  if (coefficients) return coefficients;
  const parts: Decimal[] = [PI.times(2).sqrt()];
  let factorial = ONE;
  for (let index = 1; index < terms; index++) {
    const distance = new CalcDecimal(terms - index);
    const factor = distance.pow(index - 0.5).times(distance.exp()).div(factorial);
    parts.push(index % 2 === 1 ? factor : factor.negated());
    factorial = factorial.times(index);
  }
  coefficients = parts;
  return parts;
}

function positiveFactorial(value: Decimal): Decimal {
  const parts = factorialCoefficients();
  let sum = parts[0];
  for (let index = 1; index < terms; index++) {
    sum = sum.plus(parts[index].div(value.plus(index)));
  }
  const shifted = value.plus(terms);
  return shifted.pow(value.plus(0.5)).times(shifted.negated().exp()).times(sum);
}

export function factorial(value: Decimal): Decimal {
  if (value.abs().gt(3000)) throw new CalculationError("range");
  if (value.isInteger()) {
    if (value.isNegative() && !value.isZero()) throw new CalculationError("domain");
    let result = ONE;
    for (let index = 2; index <= value.toNumber(); index++) result = result.times(index);
    return result;
  }
  if (value.gte(0)) return positiveFactorial(value);
  if (value.gt(-1)) return positiveFactorial(value.plus(1)).div(value.plus(1));
  const angle = PI.times(value.plus(1));
  return PI.div(angle.sin().times(positiveFactorial(value.negated()).div(value.negated())));
}
