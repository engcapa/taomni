import type { Decimal } from "decimal.js";
import { CalculationError } from "./calculationError";
import { ONE } from "./numbers";

type Field = readonly [key: string, en: string, zh: string];

const rate: Field = ["rate", "Rate per period (0.05 = 5%)", "每期利率（0.05 = 5%）"];
const periods: Field = ["periods", "Number of periods", "期数"];
const present: Field = ["present", "Present value", "现值"];
const future: Field = ["future", "Future value", "终值"];
const payment: Field = ["payment", "Payment at the end of each period", "期末付款额"];
const cost: Field = ["cost", "Original cost", "原始成本"];
const salvage: Field = ["salvage", "Salvage value", "残值"];
const life: Field = ["life", "Useful life in periods", "使用期数"];
const period: Field = ["period", "Period of depreciation", "折旧期"];

export const financialFunctions = {
  ctrm: { en: "Compounding term", zh: "复利期数", fields: [rate, future, present] },
  ddb: { en: "Double-declining balance", zh: "双倍余额递减折旧", fields: [cost, life, period] },
  fv: { en: "Future value", zh: "终值", fields: [payment, rate, periods] },
  gpm: { en: "Gross profit margin", zh: "毛利定价", fields: [
    cost, ["margin", "Desired margin (0.25 = 25%)", "目标毛利率（0.25 = 25%）"] as Field,
  ] },
  pmt: { en: "Periodic payment", zh: "每期付款", fields: [
    ["principal", "Loan principal", "贷款本金"] as Field, rate, periods,
  ] },
  pv: { en: "Present value", zh: "现值", fields: [payment, rate, periods] },
  rate: { en: "Periodic interest rate", zh: "每期利率", fields: [future, present, periods] },
  sln: { en: "Straight-line depreciation", zh: "直线折旧", fields: [cost, salvage, life] },
  syd: { en: "Sum-of-years' digits depreciation", zh: "年数总和折旧", fields: [cost, salvage, life, period] },
  term: { en: "Payment term", zh: "付款期数", fields: [payment, future, rate] },
} as const;

export type FinancialFunction = keyof typeof financialFunctions;

export class FinancialInputError extends CalculationError {
  constructor(readonly field: string) {
    super("domain");
  }
}

function checked(values: ReadonlyMap<string, Decimal>, field: string, test: (value: Decimal) => boolean = () => true): Decimal {
  const value = values.get(field);
  if (!value?.isFinite() || !test(value)) throw new FinancialInputError(field);
  return value;
}

/**
 * Cash flows keep their supplied sign. A positive principal has a positive
 * periodic payment. Rates are fractions per period, and payments are in arrears.
 */
export function calculateFinancial(id: FinancialFunction, values: ReadonlyMap<string, Decimal>): Decimal {
  const get = (field: string) => checked(values, field);
  const positive = (field: string) => checked(values, field, (value) => value.gt(0));
  const periodicRate = () => checked(values, "rate", (value) => value.gt(-1));
  const term = () => positive("periods");
  const depreciation = () => {
    const periods = checked(values, "life", (value) => value.isInteger() && value.gt(0));
    const asset = checked(values, "cost", (value) => value.gte(0));
    return { periods, asset };
  };
  switch (id) {
    case "ctrm": {
      const interest = periodicRate();
      if (interest.isZero()) throw new FinancialInputError("rate");
      return positive("future").div(positive("present")).ln().div(interest.plus(1).ln());
    }
    case "pmt":
    case "pv":
    case "fv": {
      const interest = periodicRate();
      const count = term();
      const factor = interest.isZero() ? count : id === "fv"
        ? interest.plus(1).pow(count).minus(1).div(interest)
        : ONE.minus(interest.plus(1).pow(count.negated())).div(interest);
      if (id === "pmt") return get("principal").div(factor);
      return get("payment").times(factor);
    }
    case "gpm": {
      const margin = checked(values, "margin", (value) => value.gte(0) && value.lt(1));
      return get("cost").div(ONE.minus(margin));
    }
    case "rate": return positive("future").div(positive("present")).pow(ONE.div(term())).minus(1);
    case "term": {
      const interest = periodicRate();
      const contribution = positive("payment");
      const target = positive("future");
      const futureFactor = ONE.plus(target.times(interest).div(contribution));
      if (!futureFactor.gt(0)) throw new FinancialInputError("future");
      return interest.isZero() ? target.div(contribution) : futureFactor.ln().div(interest.plus(1).ln());
    }
    case "sln":
    case "ddb":
    case "syd": {
      const { periods, asset } = depreciation();
      const fraction = id === "sln" ? ONE : checked(values, "period", (value) => value.isInteger() && value.gte(1) && value.lte(periods));
      if (id === "ddb") {
        const depreciationRate = ONE.times(2).div(periods);
        return asset.times(depreciationRate).times(ONE.minus(depreciationRate).pow(fraction.minus(1)));
      }
      const residual = checked(values, "salvage", (value) => value.gte(0) && value.lte(asset));
      if (id === "sln") return asset.minus(residual).div(periods);
      return asset.minus(residual).times(periods.minus(fraction).plus(1)).times(2).div(periods.times(periods.plus(1)));
    }
  }
}
