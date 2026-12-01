export type CalculationErrorCode =
  | "empty"
  | "syntax"
  | "digit"
  | "unknown-variable"
  | "unknown-function"
  | "division-by-zero"
  | "domain"
  | "range"
  | "overflow"
  | "incompatible-units";

export class CalculationError extends Error {
  constructor(readonly code: CalculationErrorCode, readonly position = 0) {
    super(code);
    this.name = "CalculationError";
  }
}
