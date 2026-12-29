import { validNano } from "./nanoUsd";

export type Settlement = {
  effectiveAtMs: number;
  usdNumerator: string;
  sourceDenominator: string;
  grossNanoUsd: string;
  grossRoundedUp: boolean;
  netRoundedUp: boolean;
};

type Basis = {
  currency: string;
  grossNano: string;
  totalNano: string;
  budgetNano: string;
  cycleStartMs: number;
  meteredAtMs: number;
  settlement?: Settlement | null;
};

function rate(n: unknown): n is string {
  return validNano(n) && n !== "0" && BigInt(n) <= 18446744073709551615n;
}

// The issuer supplies a single immutable quote. Reconstruct gross and net
// independently in integer nano-units so a credit cannot be rounded twice.
export function verifiesSettlement(item: Basis, requested: boolean): boolean {
  if (!requested) return !Object.hasOwn(item, "settlement");
  const quote = item.settlement;
  if (item.currency === "USD") return quote === null && item.totalNano === item.budgetNano;
  if (!quote || typeof quote !== "object" || Array.isArray(quote) || Object.keys(quote).length !== 6
    || !Number.isSafeInteger(quote.effectiveAtMs) || quote.effectiveAtMs < item.cycleStartMs
    || quote.effectiveAtMs > item.meteredAtMs || !validNano(quote.grossNanoUsd)
    || !rate(quote.usdNumerator) || !rate(quote.sourceDenominator)
    || ![item.grossNano, item.totalNano, item.budgetNano].every(validNano)) return false;
  const numerator = BigInt(quote.usdNumerator);
  const denominator = BigInt(quote.sourceDenominator);
  const matches = (source: string, usd: string, rounded: boolean) => {
    const scaled = BigInt(source) * numerator;
    return (scaled % denominator !== 0n) === rounded
      && (scaled + denominator - 1n) / denominator === BigInt(usd);
  };
  return matches(item.grossNano, quote.grossNanoUsd, quote.grossRoundedUp)
    && matches(item.totalNano, item.budgetNano, quote.netRoundedUp);
}
