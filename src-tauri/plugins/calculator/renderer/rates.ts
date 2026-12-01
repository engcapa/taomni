import type { Decimal } from "decimal.js";
import { CalcDecimal } from "./numbers";
import reference from "./ecbRates.json";

export interface RateSnapshot {
  schema: 1;
  date: string;
  base: "EUR";
  rates: Readonly<Record<string, string>>;
}

export const bundledRates: RateSnapshot = { ...reference, schema: 1, base: "EUR" };
export const rateUrl = "https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml";

export function validateRateSnapshot(value: unknown): RateSnapshot | null {
  if (!value || typeof value !== "object") return null;
  const { base, date, rates, schema } = value as Partial<RateSnapshot>;
  if (base !== "EUR" || schema !== 1 || typeof date !== "string"
    || !/^\d{4}-\d\d-\d\d$/.test(date) || !Number.isFinite(Date.parse(date))
    || !rates || typeof rates !== "object" || rates.EUR !== "1") return null;
  const entries = Object.entries(rates);
  if (entries.length < 2 || entries.length > 200) return null;
  const valid = entries.every(([currency, quote]) =>
    /^[A-Z]{3}$/.test(currency) && typeof quote === "string" && /^\d{1,12}(?:\.\d{1,12})?$/.test(quote)
    && new CalcDecimal(quote).gt(0));
  return valid ? { schema, base, date, rates: Object.fromEntries(entries) } : null;
}

export function convertCurrency(value: Decimal, from: string, to: string, snapshot: RateSnapshot): Decimal | null {
  const fromRate = snapshot.rates[from];
  const toRate = snapshot.rates[to];
  return fromRate && toRate ? value.times(toRate).div(fromRate) : null;
}

export function rateIsStale(snapshot: RateSnapshot, now = Date.now()) {
  return now - Date.parse(snapshot.date) >= 7 * 24 * 60 * 60 * 1000;
}
