import { useState } from "react";
import type { Decimal } from "decimal.js";
import { Button } from "../../../crates/taomni-plugin-api/frontend/ui/Button";
import { ThemedSelect } from "../../../crates/taomni-plugin-api/frontend/ui/ThemedSelect";
import { convertUnits, unitGroups } from "./conversions";
import type { Translate } from "./CalculatorKeypad";
import { formatDecimal, type CalculatorOptions } from "./numbers";
import { convertCurrency, rateIsStale, type RateSnapshot } from "./rates";

type Pairs = { source: string; target: string };

function Exchange({ source, target, sourceOptions, targetOptions, setSource, setTarget, swap, value, t }: Pairs & {
  sourceOptions: readonly { label: string; value: string }[];
  targetOptions: readonly { label: string; value: string }[];
  setSource: (value: string) => void;
  setTarget: (value: string) => void;
  swap: () => void;
  value: string;
  t: Translate;
}) {
  return <div className="calculator-converter" data-testid="calculator-converter">
    <ThemedSelect label={t("From unit", "源单位")} testId="calculator-unit-source"
      value={source} options={sourceOptions} onChange={setSource} />
    <span>{t("to", "换算为")}</span>
    <ThemedSelect label={t("To unit", "目标单位")} testId="calculator-unit-target"
      value={target} options={targetOptions} onChange={setTarget} />
    <Button variant="ghost" data-testid="calculator-unit-swap" aria-label={t("Swap units", "互换单位")} onClick={swap}>⇆</Button>
    <output aria-live="polite" data-testid="calculator-conversion-result">{value}</output>
  </div>;
}

interface ConversionProps {
  options: CalculatorOptions;
  value: Decimal | undefined;
  decimalMark: string;
  t: Translate;
}

export function PhysicalConverter({ options, value, decimalMark, t }: ConversionProps) {
  const [pair, setPair] = useState<Pairs>({ source: "degree", target: "radian" });
  const group = unitGroups.find(({ units }) => units.some(([id]) => id === pair.source))!;
  const sourceOptions = unitGroups.flatMap(({ units, en, zh }) => units.map(([id, symbol, english, chinese]) => ({
    value: id, label: t(en, zh) + " · " + t(english, chinese) + " (" + symbol + ")",
  })));
  const targetOptions = group.units.map(([id, symbol, english, chinese]) => ({
    value: id, label: t(english, chinese) + " (" + symbol + ")",
  }));
  const output = value === undefined ? "—" : formatDecimal(convertUnits(value, pair.source, pair.target), options, decimalMark)
    + " " + group.units.find(([id]) => id === pair.target)![1];
  return <Exchange {...pair} sourceOptions={sourceOptions} targetOptions={targetOptions} value={output} t={t}
    setSource={(source) => {
      const next = unitGroups.find(({ units }) => units.some(([id]) => id === source))!;
      const target = next.units.some(([id]) => id === pair.target)
        ? pair.target : next.units.find(([id]) => id !== source)?.[0] ?? source;
      setPair({ source, target });
    }}
    setTarget={(target) => setPair({ ...pair, target })}
    swap={() => setPair({ source: pair.target, target: pair.source })} />;
}

export function CurrencyConverter({ options, value, decimalMark, t, snapshot, openRates }: ConversionProps & {
  snapshot: RateSnapshot;
  openRates: () => void;
}) {
  const [pair, setPair] = useState<Pairs>({ source: snapshot.base, target: "USD" });
  const displayNames = new Intl.DisplayNames([t("en", "zh-CN")], { type: "currency" });
  const currencies = Array.from(new Set([...Object.keys(snapshot.rates), pair.source, pair.target])).sort().map((code) => ({
    value: code, label: code + " · " + (displayNames.of(code) ?? code),
  }));
  const quote = value === undefined ? null : convertCurrency(value, pair.source, pair.target, snapshot);
  const stale = rateIsStale(snapshot);
  return <>
    <Exchange {...pair} sourceOptions={currencies} targetOptions={currencies} t={t}
      value={quote ? formatDecimal(quote, options, decimalMark) + " " + pair.target : value === undefined ? "—" : t("Rate unavailable", "汇率不可用")}
      setSource={(source) => setPair({ ...pair, source })}
      setTarget={(target) => setPair({ ...pair, target })}
      swap={() => setPair({ source: pair.target, target: pair.source })} />
    <div className="calculator-rate-row">
      <span data-testid="calculator-rate-date">{t("ECB reference rates", "欧洲央行参考汇率")} · {snapshot.date}
        {stale ? " · " + t("Out of date", "已过期") : ""}</span>
      <Button variant="link" data-testid="calculator-rates" onClick={openRates}>{t("Exchange rates", "汇率")}</Button>
    </div>
  </>;
}
