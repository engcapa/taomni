import type { CalculationErrorCode } from "./calculationError";
import type { Value } from "./complex";
import { display, evaluate } from "./evaluator";
import type { CalculatorOptions } from "./numbers";

export interface Calculation {
  id: number;
  expression: string;
  value: Value;
}

interface Selection {
  start: number;
  end: number;
}

interface Edit {
  expression: string;
  selection: Selection;
  answer: Value | undefined;
  exactPrefix: string;
  evaluated: boolean;
  variables: ReadonlyMap<string, Value>;
  history: readonly Calculation[];
}

export interface CalculatorState extends Edit {
  undo: readonly Edit[];
  error: { code: CalculationErrorCode; position: number } | null;
  nextId: number;
}

type Action =
  | { type: "edit"; text: string; selection: Selection }
  | { type: "insert"; text: string; selection: Selection; replaceAnswer?: boolean }
  | { type: "backspace"; selection: Selection }
  | { type: "submit"; options: CalculatorOptions; decimalMark: string }
  | { type: "calculated"; label: string; value: Value; options: CalculatorOptions; decimalMark: string }
  | { type: "reformat"; options: CalculatorOptions; decimalMark: string }
  | { type: "error"; code: CalculationErrorCode }
  | { type: "undo" }
  | { type: "clear" }
  | { type: "clear-history" }
  | { type: "recall"; entry: Calculation };

const END_OF_EXPRESSION = /^[+\-−×*÷/^%!]$/;
const afterNumber = /^[\s+\-−×*÷/^%!]/;
const maxEntries = 200;

export const initialCalculatorState = (): CalculatorState => ({
  expression: "",
  selection: { start: 0, end: 0 },
  answer: undefined,
  exactPrefix: "",
  evaluated: false,
  variables: new Map(),
  history: [],
  undo: [],
  error: null,
  nextId: 0,
});

function end(text: string): Selection {
  return { start: text.length, end: text.length };
}

function remember(state: CalculatorState): readonly Edit[] {
  const { undo, error: _error, nextId: _nextId, ...edit } = state;
  return [...undo.slice(-maxEntries + 1), edit];
}

function edit(state: CalculatorState, text: string, selection: Selection): CalculatorState {
  if (text === state.expression) return { ...state, selection, error: null };
  const prefix = state.exactPrefix;
  const keepsPrefix = prefix && text.startsWith(prefix) && afterNumber.test(text.slice(prefix.length));
  return {
    ...state, expression: text, selection, evaluated: false, undo: remember(state),
    exactPrefix: keepsPrefix ? prefix : "", error: null,
  };
}

function record(
  state: CalculatorState,
  expression: string,
  value: Value,
  options: CalculatorOptions,
  decimalMark: string,
): CalculatorState {
  const formatted = display(value, options, decimalMark);
  return {
    ...state, expression: formatted, exactPrefix: formatted, selection: end(formatted), evaluated: true,
    answer: value, error: null, undo: remember(state), nextId: state.nextId + 1,
    history: [...state.history.slice(-maxEntries + 1), { id: state.nextId, expression, value }],
  };
}

function replaceSelection(state: CalculatorState, text: string, selection: Selection, replaceAnswer = false) {
  if (state.evaluated && replaceAnswer && !END_OF_EXPRESSION.test(text)) return edit(state, text, end(text));
  const { start, end: finish } = selection;
  const next = state.expression.slice(0, start) + text + state.expression.slice(finish);
  const cursor = start + text.length;
  return edit(state, next, { start: cursor, end: cursor });
}

export function calculationInput(state: CalculatorState): string {
  return state.exactPrefix ? "ans" + state.expression.slice(state.exactPrefix.length) : state.expression;
}

export function calculatorReducer(state: CalculatorState, action: Action): CalculatorState {
  switch (action.type) {
    case "edit": return edit(state, action.text, action.selection);
    case "insert": return replaceSelection(state, action.text, action.selection, action.replaceAnswer);
    case "backspace": {
      const { start, end: finish } = action.selection;
      const cursor = start === finish ? Math.max(0, start - 1) : start;
      return replaceSelection(state, "", { start: cursor, end: finish });
    }
    case "submit": {
      if (state.evaluated) return state;
      const expression = calculationInput(state);
      const result = evaluate(expression, action.options, {
        previous: state.answer, variables: state.variables, decimalMark: action.decimalMark,
      });
      if (!result.ok) {
        const offset = state.exactPrefix && result.position >= 3 ? state.exactPrefix.length - 3 : 0;
        return { ...state, error: { code: result.code, position: result.position + offset } };
      }
      const next = record(state, state.expression, result.value, action.options, action.decimalMark);
      return result.assignment
        ? { ...next, variables: new Map(state.variables).set(result.assignment, result.value) }
        : next;
    }
    case "calculated": return record(state, action.label, action.value, action.options, action.decimalMark);
    case "reformat": {
      if (!state.evaluated || !state.answer) return state;
      const text = display(state.answer, action.options, action.decimalMark);
      return { ...state, expression: text, exactPrefix: text, selection: end(text), error: null };
    }
    case "error": return { ...state, error: { code: action.code, position: state.selection.start } };
    case "undo": {
      const previous = state.undo.at(-1);
      return previous ? { ...state, ...previous, undo: state.undo.slice(0, -1), error: null } : state;
    }
    case "clear": return edit(state, "", end(""));
    case "clear-history":
      return state.history.length ? { ...state, undo: remember(state), history: [] } : state;
    case "recall": return edit(state, action.entry.expression, end(action.entry.expression));
  }
}
