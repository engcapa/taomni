import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import type { CalculatorOptions } from "./numbers";
import { digitIsEnabled } from "./programmer";

export type Translate = (en: string, zh: string) => string;

const regular = [
  [["clear", "⌫"], ["open", "("], ["close", ")"], ["mod", "mod"], ["pi", "π"]],
  [["7", "7"], ["8", "8"], ["9", "9"], ["divide", "÷"], ["root", "√"]],
  [["4", "4"], ["5", "5"], ["6", "6"], ["multiply", "×"], ["square", "x²"]],
  [["1", "1"], ["2", "2"], ["3", "3"], ["subtract", "−"], ["equals", "="]],
  [["0", "0"], ["decimal", "."], ["percent", "%"], ["add", "+"]],
] as const;

const programmer = [
  [["clear", "⌫"], ["open", "("], ["close", ")"], ["mod", "mod"], ["pi", "π"]],
  [["C", "C"], ["D", "D"], ["E", "E"], ["F", "F"], ["divide", "÷"], ["root", "√"]],
  [["8", "8"], ["9", "9"], ["A", "A"], ["B", "B"], ["multiply", "×"], ["decimal", "."]],
  [["4", "4"], ["5", "5"], ["6", "6"], ["7", "7"], ["subtract", "−"], ["equals", "="]],
  [["0", "0"], ["1", "1"], ["2", "2"], ["3", "3"], ["add", "+"]],
] as const;

const names: Record<string, [string, string]> = {
  clear: ["Clear expression", "清空算式"], open: ["Open parenthesis", "左括号"], close: ["Close parenthesis", "右括号"],
  mod: ["Modulo", "取模"], pi: ["Pi", "圆周率"], log: ["Logarithm", "对数"], root: ["Square root", "平方根"],
  square: ["Square", "平方"], power: ["Power", "乘方"], divide: ["Divide", "除"], multiply: ["Multiply", "乘"],
  subtract: ["Subtract", "减"], add: ["Add", "加"], equals: ["Calculate", "计算"],
  decimal: ["Decimal point", "小数点"], percent: ["Percent", "百分比"],
};

const insertions: Record<string, string> = { mod: " mod ", square: "²", power: "^", log: "log(" };

export function CalculatorKeypad({ options, decimalMark, t, insert, clear, submit }: {
  options: CalculatorOptions;
  decimalMark: string;
  t: Translate;
  insert: (text: string, startsNew?: boolean) => void;
  clear: () => void;
  submit: () => void;
}) {
  const program = options.mode === "programming";
  const rows = program ? programmer : regular;
  return <div className="calculator-keypad" data-testid="calculator-keypad" data-programmer={program}
    role="group" aria-label={t("Calculator keypad", "计算键盘")}>
    {rows.map((row, rowIndex) => row.map(([key, text], columnIndex) => {
      const [id, glyph] = options.mode === "financial" && key === "pi" ? ["log", "log"]
        : options.mode === "financial" && key === "square" ? ["power", "xʸ"] : [key, text];
      const number = /^[0-9A-F]$/.test(id);
      const disabled = number && program && !digitIsEnabled(id, options.base);
      const name = names[id] ? t(...names[id]) : id;
      return <Button key={id} className="calculator-key" data-testid={"calculator-key-" + id} data-digit={number}
        variant={id === "equals" ? "primary" : id === "clear" ? "danger" : "default"}
        aria-label={name} title={disabled ? t("Digit unavailable in this base", "该进制不可用此数字") : name}
        style={{ gridRow: id === "equals" ? "4 / span 2" : rowIndex + 1,
          gridColumn: program && rowIndex === 0 && id === "pi" ? "5 / span 2" : columnIndex + 1 }}
        disabled={disabled}
        onClick={() => {
          if (id === "equals") submit();
          else if (id === "clear") clear();
          else insert(id === "decimal" ? decimalMark : insertions[id] ?? glyph, number || id === "decimal");
        }}>
        {id === "decimal" ? decimalMark : glyph}
      </Button>;
    }))}
  </div>;
}
