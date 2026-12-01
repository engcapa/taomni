import { useId, useState, type FormEvent } from "react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal";
import type { Translate } from "./CalculatorKeypad";
import type { AngleUnit, CalculatorOptions, NumberFormat, WordSize } from "./numbers";

export function CalculatorPreferences({ options, t, onCancel, onSave }: {
  options: CalculatorOptions;
  t: Translate;
  onCancel: () => void;
  onSave: (options: CalculatorOptions) => void;
}) {
  const [draft, setDraft] = useState(options);
  const id = useId();
  const set = <Key extends keyof CalculatorOptions>(key: Key, value: CalculatorOptions[Key]) =>
    setDraft((previous) => ({ ...previous, [key]: value }));
  const submit = (event: FormEvent) => { event.preventDefault(); onSave(draft); };
  return <Modal title={t("Calculator preferences", "计算器偏好")} testId="calculator-preferences"
    initialFocus='[data-testid="calculator-number-format"]' closeLabel={t("Close", "关闭")} onCancel={onCancel}
    footer={<>
      <Button onClick={onCancel}>{t("Cancel", "取消")}</Button>
      <Button type="submit" form={id} variant="primary" data-testid="calculator-preferences-save">{t("Apply", "应用")}</Button>
    </>}>
    <form id={id} onSubmit={submit} className="calculator-form">
      <label><span>{t("Number format", "显示格式")}</span>
        <select className="taomni-input" value={draft.format} data-testid="calculator-number-format"
          onChange={(event) => set("format", event.target.value as NumberFormat)}>
          <option value="automatic">{t("Automatic", "自动")}</option>
          <option value="fixed">{t("Fixed", "定点")}</option>
          <option value="scientific">{t("Scientific", "科学")}</option>
          <option value="engineering">{t("Engineering", "工程")}</option>
        </select>
      </label>
      <label><span>{t("Decimal places", "小数位")}</span>
        <input type="number" className="taomni-input" data-testid="calculator-decimal-places"
          min={0} max={30} required value={draft.places}
          onChange={(event) => set("places", event.target.valueAsNumber)} />
      </label>
      <label><span>{t("Angle unit", "角度单位")}</span>
        <select className="taomni-input" value={draft.angle} data-testid="calculator-angle-unit"
          onChange={(event) => set("angle", event.target.value as AngleUnit)}>
          <option value="degrees">{t("Degrees", "度")}</option>
          <option value="radians">{t("Radians", "弧度")}</option>
          <option value="gradians">{t("Gradians", "百分度")}</option>
        </select>
      </label>
      <label><span>{t("Word size", "位宽")}</span>
        <select className="taomni-input" value={draft.wordSize} data-testid="calculator-word-size"
          onChange={(event) => set("wordSize", Number(event.target.value) as WordSize)}>
          {[8, 16, 32, 64].map((size) => <option key={size} value={size}>{size} {t("bits", "位")}</option>)}
        </select>
      </label>
      <label className="calculator-check"><input type="checkbox" checked={draft.group}
        onChange={(event) => set("group", event.target.checked)} />{t("Group thousands", "显示千分位")}</label>
      <label className="calculator-check"><input type="checkbox" checked={draft.trailingZeros}
        onChange={(event) => set("trailingZeros", event.target.checked)} />{t("Show trailing zeroes", "显示末尾零")}</label>
    </form>
  </Modal>;
}
