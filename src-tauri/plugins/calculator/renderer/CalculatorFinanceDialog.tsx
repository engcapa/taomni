import { useId, useState, type FormEvent } from "react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal";
import type { Decimal } from "decimal.js";
import type { Translate } from "./CalculatorKeypad";
import { evaluate } from "./evaluator";
import { calculateFinancial, financialFunctions, FinancialInputError, type FinancialFunction } from "./finance";

export function CalculatorFinanceDialog({ operation, decimalMark, t, onCancel, onResult }: {
  operation: FinancialFunction;
  decimalMark: string;
  t: Translate;
  onCancel: () => void;
  onResult: (description: string, value: Decimal) => void;
}) {
  const prefix = useId();
  const [invalid, setInvalid] = useState("");
  const { fields, en, zh } = financialFunctions[operation];
  const title = t(en, zh);

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = event.currentTarget;
    const values = new FormData(form);
    const input = new Map<string, Decimal>();
    try {
      for (const [key] of fields) {
        const result = evaluate(String(values.get(key) ?? ""), undefined, { decimalMark });
        if (!result.ok || !result.value.im.isZero()) throw new FinancialInputError(key);
        input.set(key, result.value.re);
      }
      const value = calculateFinancial(operation, input);
      if (!value.isFinite()) throw new FinancialInputError(fields[0][0]);
      onResult(operation.toUpperCase() + "(" + fields.map(([key]) => values.get(key)).join(", ") + ")", value);
    } catch (error) {
      if (!(error instanceof FinancialInputError)) throw error;
      setInvalid(error.field);
      form.querySelector<HTMLInputElement>('[name="' + error.field + '"]')?.focus();
    }
  }

  return <Modal title={title} testId="calculator-financial-dialog" initialFocus='[data-calculator-first="true"]'
    closeLabel={t("Close", "关闭")} onCancel={onCancel}
    footer={<>
      <Button onClick={onCancel}>{t("Cancel", "取消")}</Button>
      <Button type="submit" form={prefix} variant="primary" data-testid="calculator-finance-submit">{t("Calculate", "计算")}</Button>
    </>}>
    <form id={prefix} onSubmit={submit} className="calculator-form">
      {fields.map(([key, english, chinese], index) => <label key={key}>
        <span>{t(english, chinese)}</span>
        <input name={key} className="taomni-input" data-testid={"calculator-finance-" + key} data-calculator-first={index === 0}
          inputMode="decimal" autoComplete="off" spellCheck={false} aria-invalid={invalid === key || undefined}
          aria-describedby={invalid === key ? prefix + "-error" : undefined}
          onChange={() => { if (invalid === key) setInvalid(""); }} />
        {invalid === key && <span id={prefix + "-error"} role="alert" className="calculator-error">
          {t("Enter a valid value for this parameter.", "请输入有效的参数值。")}
        </span>}
      </label>)}
    </form>
  </Modal>;
}
