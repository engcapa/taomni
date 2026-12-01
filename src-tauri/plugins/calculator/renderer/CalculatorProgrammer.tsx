import type { Decimal } from "decimal.js";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import type { Translate } from "./CalculatorKeypad";
import { formatRadix, checkedWord } from "./programmer";
import { CalcDecimal, type Base, type CalculatorOptions } from "./numbers";

const bases: readonly Base[] = [10, 2, 8, 16];
const subscript: Record<Base, string> = { 2: "₂", 8: "₈", 10: "₁₀", 16: "₁₆" };

export function CalculatorProgrammer({ options, value, onBase, onBit, t }: {
  options: CalculatorOptions;
  value: Decimal | undefined;
  onBase: (base: Base) => void;
  onBit: (index: number) => void;
  t: Translate;
}) {
  let bits: bigint | null;
  try { bits = checkedWord(value ?? new CalcDecimal(0), options.wordSize); }
  catch { bits = null; }
  const alternatives = value?.isInteger() && value.e <= 100
    ? bases.filter((base) => base !== options.base).map((base) => formatRadix(value, base, 0) + subscript[base])
    : [];
  const names: Record<Base, string> = {
    2: t("Binary", "二进制"), 8: t("Octal", "八进制"), 10: t("Decimal", "十进制"), 16: t("Hexadecimal", "十六进制"),
  };
  const groupSize = Math.min(16, options.wordSize);
  return <>
    <div className="calculator-base-row">
      <select className="taomni-input" data-testid="calculator-base" value={options.base} aria-label={t("Number base", "数值进制")}
        onChange={(event) => onBase(Number(event.target.value) as Base)}>
        {bases.map((base) => <option value={base} key={base}>{names[base]}</option>)}
      </select>
      <output className="calculator-bases" data-testid="calculator-base-conversions" aria-live="polite">
        {alternatives.join(" = ")}
      </output>
    </div>
    <div data-testid="calculator-bits" className="calculator-bits" role="group" aria-label={t("Bit array", "位阵列")}>
      {Array.from({ length: options.wordSize / groupSize }, (_, row) => {
        const maximum = options.wordSize - row * groupSize - 1;
        return <div className="calculator-bit-row" key={maximum}>
          <span aria-hidden="true">{maximum}</span>
          <div className="calculator-bit-values">
            {Array.from({ length: groupSize }, (_, offset) => {
              const index = maximum - offset;
              const checked = bits !== null && (bits & (1n << BigInt(index))) !== 0n;
              return <Button key={index} variant="ghost" className="calculator-bit" data-testid={"calculator-bit-" + index}
                aria-label={t("Bit " + index, "位 " + index)} aria-pressed={checked}
                title={bits === null ? t("Value does not fit an integer word", "当前值无法用此位宽表示") : undefined}
                disabled={bits === null} onClick={() => onBit(index)}>
                {checked ? "1" : "0"}
              </Button>;
            })}
          </div>
          <span aria-hidden="true">{maximum - groupSize + 1}</span>
        </div>;
      })}
    </div>
  </>;
}
