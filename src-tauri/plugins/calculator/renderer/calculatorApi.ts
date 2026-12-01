import { defaultOptions, type CalculatorOptions, type CalculatorMode, type NumberFormat, type AngleUnit } from "./numbers";

export interface CalculatorApi {
  native?: boolean;
  calculatorRateUpdates?: boolean;
  invoke<T = unknown>(command: string, params?: unknown, options?: { signal?: AbortSignal }): Promise<T>;
}

export interface CalculatorProps {
  active: boolean;
  api: CalculatorApi;
}

export type Preferences = { schema: 1; options: CalculatorOptions };

export const modes: readonly CalculatorMode[] = ["basic", "advanced", "financial", "programming", "keyboard"];
const formats: readonly NumberFormat[] = ["automatic", "fixed", "scientific", "engineering"];
const angleUnits: readonly AngleUnit[] = ["degrees", "radians", "gradians"];

export function normalizePreferences(value: unknown): CalculatorOptions {
  if (!value || typeof value !== "object" || (value as Partial<Preferences>).schema !== 1) return { ...defaultOptions };
  const input = (value as Preferences).options;
  if (!input || typeof input !== "object") return { ...defaultOptions };
  return {
    mode: modes.includes(input.mode) ? input.mode : defaultOptions.mode,
    format: formats.includes(input.format) ? input.format : defaultOptions.format,
    angle: angleUnits.includes(input.angle) ? input.angle : defaultOptions.angle,
    base: [2, 8, 10, 16].includes(input.base) ? input.base : defaultOptions.base,
    wordSize: [8, 16, 32, 64].includes(input.wordSize) ? input.wordSize : defaultOptions.wordSize,
    places: Number.isInteger(input.places) && input.places >= 0 && input.places <= 30 ? input.places : defaultOptions.places,
    group: input.group === true,
    trailingZeros: input.trailingZeros === true,
  };
}
