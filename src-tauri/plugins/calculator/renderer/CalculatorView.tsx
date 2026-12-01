import { useEffect, useId, useLayoutEffect, useMemo, useReducer, useRef, useState, type KeyboardEvent } from "react";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { Modal } from "../../../crates/taomni-plugin-api/frontend/ui/Modal";
import { ModuleActionMenu, type ModuleMenuItem } from "../../../crates/taomni-plugin-api/frontend/ui/ModuleActionMenu";
import { CurrencyConverter, PhysicalConverter } from "./CalculatorConverter";
import { CalculatorFinanceDialog } from "./CalculatorFinanceDialog";
import { CalculatorKeypad, type Translate } from "./CalculatorKeypad";
import { CalculatorPreferences } from "./CalculatorPreferences";
import { CalculatorProgrammer } from "./CalculatorProgrammer";
import { modes, type CalculatorProps } from "./calculatorApi";
import { CalculationError, type CalculationErrorCode } from "./calculationError";
import { calculationInput, calculatorReducer, initialCalculatorState } from "./calculatorState";
import { real } from "./complex";
import { display, evaluate } from "./evaluator";
import { financialFunctions, type FinancialFunction } from "./finance";
import { CalcDecimal, type CalculatorMode, type CalculatorOptions } from "./numbers";
import { toggleBit } from "./programmer";
import { bundledRates, validateRateSnapshot } from "./rates";
import { useCalculatorPreferences } from "./useCalculatorPreferences";
import selectStyles from "../../../crates/taomni-plugin-api/frontend/ui/themedSelect.css?inline";
import styles from "./calculator.css?inline";

const modeNames: Record<CalculatorMode, [string, string]> = {
  basic: ["Basic", "基本"], advanced: ["Advanced", "科学"], financial: ["Financial", "财务"],
  programming: ["Programming", "程序员"], keyboard: ["Keyboard", "纯键盘"],
};

const errorLabels: Record<CalculationErrorCode, [string, string]> = {
  empty: ["Enter an expression.", "请输入算式。"], syntax: ["Check the expression.", "请检查算式格式。"],
  digit: ["This digit is invalid for the selected base.", "该数字不适用于所选进制。"],
  "unknown-variable": ["Unknown variable.", "未知变量。"], "unknown-function": ["Unknown function.", "未知函数。"],
  "division-by-zero": ["Division by zero is undefined.", "除数不能为零。"],
  domain: ["The operation is undefined for these inputs.", "该运算不适用于当前输入。"],
  range: ["The expression exceeds the supported range.", "算式超出支持范围。"],
  overflow: ["The number does not fit the selected word size.", "数值超出所选位宽。"],
  "incompatible-units": ["Choose two units in the same category.", "请选择同一量纲的两个单位。"],
};

const scientificKeys = [
  ["sin", "Sine", "正弦", "sin("], ["cos", "Cosine", "余弦", "cos("], ["tan", "Tangent", "正切", "tan("],
  ["asin", "Inverse sine", "反正弦", "asin("], ["acos", "Inverse cosine", "反余弦", "acos("],
  ["atan", "Inverse tangent", "反正切", "atan("], ["sinh", "Hyperbolic sine", "双曲正弦", "sinh("],
  ["cosh", "Hyperbolic cosine", "双曲余弦", "cosh("], ["tanh", "Hyperbolic tangent", "双曲正切", "tanh("],
  ["ln", "Natural logarithm", "自然对数", "ln("], ["log", "Logarithm", "对数", "log("],
  ["exp", "Exponential", "指数", "e^"], ["e", "Euler's number", "自然常数", "e"],
  ["pow", "Power", "乘方", "^"], ["inverse", "Reciprocal", "倒数", "⁻¹"], ["factorial", "Factorial", "阶乘", "!"],
  ["abs", "Absolute value", "绝对值", "abs("], ["i", "Imaginary unit", "虚数单位", "i"],
  ["re", "Real part", "实部", "Re("], ["im", "Imaginary part", "虚部", "Im("],
  ["conj", "Conjugate", "共轭", "conj("], ["arg", "Argument", "辐角", "arg("],
  ["answer", "Previous result", "上一个结果", "_"],
] as const;

const programmingKeys = [
  ["and", "Bitwise AND", "按位与", " AND "], ["or", "Bitwise OR", "按位或", " OR "],
  ["xor", "Bitwise XOR", "按位异或", " XOR "], ["not", "Bitwise NOT", "按位非", "NOT "],
  ["ones", "Ones' complement", "反码", "ones("], ["twos", "Two's complement", "补码", "twos("],
  ["left", "Shift left", "左移", " << "], ["right", "Shift right", "右移", " >> "],
  ["log2", "Binary logarithm", "二进制对数", "log₂("], ["int", "Integer part", "整数部分", "int("],
  ["frac", "Fractional part", "小数部分", "frac("],
] as const;

function useCalculatorLocale() {
  const host = (globalThis as typeof globalThis & {
    __taomniHost?: { i18n: { useLocale: () => { locale: string } } };
  }).__taomniHost;
  return host?.i18n.useLocale().locale ?? "en";
}

export default function CalculatorView({ active, api }: CalculatorProps) {
  const locale = useCalculatorLocale();
  const t: Translate = (en, zh) => locale === "zh-CN" ? zh : en;
  const decimalMark = useMemo(() => new Intl.NumberFormat(locale).formatToParts(1.1).find(({ type }) => type === "decimal")?.value ?? ".", [locale]);
  const { options, save, error: preferenceError, saving } = useCalculatorPreferences(api);
  const [state, dispatch] = useReducer(calculatorReducer, undefined, initialCalculatorState);
  const [preferencesOpen, setPreferencesOpen] = useState(false);
  const [ratesOpen, setRatesOpen] = useState(false);
  const [finance, setFinance] = useState<FinancialFunction | null>(null);
  const [snapshot, setSnapshot] = useState(bundledRates);
  const [copyMessage, setCopyMessage] = useState("");
  const input = useRef<HTMLInputElement>(null);
  const scrollHistory = useRef<HTMLDivElement>(null);
  const pendingFocus = useRef(false);
  const errorId = useId();
  const isMac = /Mac|iPhone|iPad/i.test(navigator.platform);

  useEffect(() => {
    const source = new AbortController();
    void api.invoke("calculator/rates/read", undefined, { signal: source.signal }).then((rates) => {
      const verified = validateRateSnapshot(rates);
      if (!source.signal.aborted && verified && verified.date >= bundledRates.date) setSnapshot(verified);
    }).catch(() => {});
    return () => source.abort();
  }, [api]);
  useEffect(() => { if (active) input.current?.focus({ preventScroll: true }); }, [active]);
  useLayoutEffect(() => {
    if (!active || !pendingFocus.current || !input.current) return;
    pendingFocus.current = false;
    input.current.focus({ preventScroll: true });
    input.current.setSelectionRange(state.selection.start, state.selection.end);
  }, [active, state]);
  useLayoutEffect(() => {
    if (scrollHistory.current) scrollHistory.current.scrollTop = scrollHistory.current.scrollHeight;
  }, [state.history]);

  const realValue = useMemo(() => {
    if (options.mode === "basic" || !state.expression.trim()) return undefined;
    if (state.evaluated && state.answer) return state.answer.im.isZero() ? state.answer.re : undefined;
    const result = evaluate(calculationInput(state), options, { previous: state.answer, variables: state.variables, decimalMark });
    return result.ok && result.value.im.isZero() ? result.value.re : undefined;
  }, [options, state, decimalMark]);

  function changePreferences(next: CalculatorOptions) {
    save(next);
    if (state.evaluated) dispatch({ type: "reformat", options: next, decimalMark });
  }

  function selected() {
    const field = input.current;
    return { start: field?.selectionStart ?? state.selection.start, end: field?.selectionEnd ?? state.selection.end };
  }

  function act(action: Parameters<typeof dispatch>[0]) {
    pendingFocus.current = true;
    setCopyMessage("");
    dispatch(action);
  }
  function insert(text: string, replaceAnswer = false) {
    act({ type: "insert", text, selection: selected(), replaceAnswer });
  }
  function submit() {
    act({ type: "submit", options, decimalMark });
  }
  function undo() {
    act({ type: "undo" });
  }
  function toggle(index: number) {
    try {
      const value = toggleBit(realValue ?? new CalcDecimal(0), index, options.wordSize);
      act({ type: "calculated", label: t("Toggle bit " + index, "切换位 " + index), value: real(value), options, decimalMark });
    } catch (error) {
      if (!(error instanceof CalculationError)) throw error;
      act({ type: "error", code: error.code });
    }
  }
  async function copyAnswer() {
    if (!state.answer) return;
    try {
      await navigator.clipboard.writeText(display(state.answer, options, decimalMark));
      setCopyMessage(t("Result copied", "已复制结果"));
    } catch {
      setCopyMessage(t("Select the result and copy it with the keyboard.", "请选中结果并使用快捷键复制。"));
      input.current?.focus();
      input.current?.select();
    }
  }
  function inputKey(event: KeyboardEvent<HTMLInputElement>) {
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    const mod = isMac ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
    const key = event.key.toLowerCase();
    if (!event.altKey && mod && !event.shiftKey && ["r", "p", "z"].includes(key)) {
      event.preventDefault();
      event.stopPropagation();
      if (key === "z") undo();
      else insert(key === "r" ? "√" : "π");
    } else if (!event.ctrlKey && !event.metaKey && !event.altKey
      && (event.key === "Enter" || (event.key === "=" && !/^[\p{L}]+$/u.test(state.expression.trim())))) {
      event.preventDefault();
      event.stopPropagation();
      submit();
    } else if (state.evaluated && event.key.length === 1 && !event.ctrlKey && !event.altKey && !event.metaKey && /[0-9.,]/.test(event.key)) {
      event.preventDefault();
      insert(event.key, true);
    }
  }

  const extraKeys = options.mode === "programming" ? [...programmingKeys, ...scientificKeys] : scientificKeys;
  const additional: ModuleMenuItem[] = options.mode === "financial"
    ? (Object.keys(financialFunctions) as FinancialFunction[]).map((id) => ({
      testId: "calculator-more-" + id, label: id.toUpperCase() + " · " + t(financialFunctions[id].en, financialFunctions[id].zh),
      onClick: () => setFinance(id),
    }))
    : extraKeys.map(([id, en, zh, text]) => ({ testId: "calculator-more-" + id, label: t(en, zh), onClick: () => insert(text) }));
  const menu: ModuleMenuItem[] = [
    { testId: "calculator-options-preferences", label: t("Preferences", "偏好设置"), onClick: () => setPreferencesOpen(true) },
    { testId: "calculator-options-copy", label: t("Copy result", "复制结果"), disabled: !state.answer, onClick: () => { void copyAnswer(); } },
    { testId: "calculator-options-clear-history", label: t("Clear history", "清空历史"), disabled: !state.history.length, onClick: () => act({ type: "clear-history" }) },
  ];
  const conversion = <PhysicalConverter options={options} value={realValue} decimalMark={decimalMark} t={t} />;

  return <section className="calculator-shell" data-testid="calculator" data-mode={options.mode}
    data-preferences={saving ? "saving" : preferenceError ? "failed" : "saved"}
    aria-label={t("Calculator", "计算器")}>
    <style>{selectStyles + styles}</style>
    <div className="calculator-header">
      <Button variant="ghost" data-testid="calculator-undo" onClick={undo} disabled={state.undo.length === 0}
        title={isMac ? "⌘Z" : "Ctrl+Z"}>{t("Undo", "撤销")}</Button>
      <select data-testid="calculator-mode" className="taomni-input" aria-label={t("Calculator mode", "计算器模式")}
        value={options.mode} onChange={(event) => {
          const mode = event.target.value as CalculatorMode;
          changePreferences({ ...options, mode });
          if (mode === "keyboard") input.current?.focus({ preventScroll: true });
        }}>
        {modes.map((mode) => <option key={mode} value={mode}>{t(...modeNames[mode])}</option>)}
      </select>
      <ModuleActionMenu label={t("Calculator options", "计算器选项")} closeLabel={t("Close", "关闭")}
        testId="calculator-options" items={menu}>⋯</ModuleActionMenu>
    </div>
    {options.mode === "keyboard" && conversion}
    <div className="calculator-history" ref={scrollHistory} role="log"
      aria-label={t("Calculation history", "计算历史")} data-testid="calculator-history">
      {state.history.map((entry) => <Button key={entry.id} className="calculator-history-entry" variant="ghost"
        data-testid="calculator-history-entry" onClick={() => act({ type: "recall", entry })}>
        <span>{entry.expression}</span><span aria-hidden="true">=</span><strong>{display(entry.value, options, decimalMark)}</strong>
      </Button>)}
    </div>
    <input ref={input} className="taomni-input calculator-expression" data-testid="calculator-expression"
      value={state.expression} aria-label={t("Expression", "算式")} autoComplete="off" spellCheck={false}
      aria-invalid={Boolean(state.error) || undefined} aria-describedby={state.error ? errorId : undefined}
      onChange={(event) => dispatch({ type: "edit", text: event.currentTarget.value, selection: selected() })}
      onKeyDown={inputKey} />
    <output className="sr-only" aria-live="polite" data-testid="calculator-result">
      {state.answer ? display(state.answer, options, decimalMark) : ""}
    </output>
    {state.error && <p id={errorId} className="calculator-error" data-testid="calculator-error"
      data-position={state.error.position} role="alert">{t(...errorLabels[state.error.code])}</p>}
    {copyMessage && <p className="calculator-feedback" role="status">{copyMessage}</p>}
    {preferenceError && <p className="calculator-error" role="alert">{preferenceError === "read"
      ? t("Calculator preferences could not be read.", "无法读取计算器偏好。")
      : t("Calculator preferences could not be saved.", "无法保存计算器偏好。")}</p>}
    {options.mode === "advanced" && conversion}
    {options.mode === "financial" && <CurrencyConverter {...{ options, value: realValue, decimalMark, t, snapshot }} openRates={() => setRatesOpen(true)} />}
    {options.mode === "programming" && <CalculatorProgrammer options={options} value={realValue} t={t} onBit={toggle}
      onBase={(base) => changePreferences({ ...options, base })} />}
    {options.mode !== "basic" && options.mode !== "keyboard" && <div className="calculator-more-row">
      <ModuleActionMenu label={t("More commands", "更多命令")} closeLabel={t("Close", "关闭")}
        testId="calculator-more" items={additional}>
        {t("More", "更多")} ⋯
      </ModuleActionMenu>
    </div>}
    {options.mode !== "keyboard" && <CalculatorKeypad {...{ options, decimalMark, t, insert, submit }} clear={() => act({ type: "clear" })} />}
    {preferencesOpen && <CalculatorPreferences {...{ options, t }} onCancel={() => setPreferencesOpen(false)}
      onSave={(next) => { changePreferences(next); setPreferencesOpen(false); }} />}
    {finance && <CalculatorFinanceDialog operation={finance} {...{ t, decimalMark }} onCancel={() => setFinance(null)}
      onResult={(label, value) => {
        setFinance(null);
        dispatch({ type: "calculated", label, value: real(value), options, decimalMark });
      }} />}
    {ratesOpen && <Modal title={t("Exchange rates", "汇率")} testId="calculator-rate-dialog"
      initialFocus='[data-testid="calculator-close-rates"]' onCancel={() => setRatesOpen(false)}
      footer={<Button data-testid="calculator-close-rates" onClick={() => setRatesOpen(false)}>{t("Close", "关闭")}</Button>}>
      <p>{t("European Central Bank reference rates", "欧洲中央银行参考汇率")}</p>
      <p>{snapshot.date} · {Object.keys(snapshot.rates).length} {t("currencies", "种货币")}</p>
    </Modal>}
  </section>;
}
