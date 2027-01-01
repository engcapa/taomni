import { billingIdentifier } from "./billingTerms";
import { validNano } from "./nanoUsd";
import { fields } from "./workerOperation";

export type Exchange = {
  usdNumerator: string;
  sourceDenominator: string;
};

export type Settlement = Exchange & {
  effectiveAtMs: number;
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

function applicable(quote: Exchange & { effectiveAtMs: number }, start: number, metered: number) {
  return Number.isSafeInteger(quote.effectiveAtMs) && quote.effectiveAtMs >= start && quote.effectiveAtMs <= metered
    && rate(quote.usdNumerator) && rate(quote.sourceDenominator);
}

// The issuer supplies a single immutable quote. Reconstruct gross and net
// independently in integer nano-units so a credit cannot be rounded twice.
function convert(source: string, quote: Exchange) {
  const scaled = BigInt(source) * BigInt(quote.usdNumerator);
  const denominator = BigInt(quote.sourceDenominator);
  return { amount: (scaled + denominator - 1n) / denominator, rounded: scaled % denominator !== 0n };
}

export function verifiesSettlement(item: Basis, requested: boolean): boolean {
  if (!requested) return !Object.hasOwn(item, "settlement");
  const quote = item.settlement;
  if (item.currency === "USD") return quote === null && item.totalNano === item.budgetNano;
  if (!quote || !fields(quote, 6) || !applicable(quote, item.cycleStartMs, item.meteredAtMs)
    || ![item.grossNano, item.totalNano, item.budgetNano, quote.grossNanoUsd].every(validNano)) return false;
  const gross = convert(item.grossNano, quote);
  const net = convert(item.totalNano, quote);
  return gross.amount === BigInt(quote.grossNanoUsd) && gross.rounded === quote.grossRoundedUp
    && net.amount === BigInt(item.budgetNano) && net.rounded === quote.netRoundedUp;
}

type QuotedCharge = Pick<Basis, "grossNano" | "totalNano" | "cycleStartMs" | "meteredAtMs"> & {
  usdSettlement?: {
    quote: Exchange & { quoteId: string; effectiveAtMs: number };
    grossNano: string;
    totalNano: string;
  } | null;
};

// Pasted foreign statements carry the actual quote. Keep only its ratio
// for a correction. Never echo the issuer's quote ID to the user.
export function checkedExchange(charge: QuotedCharge): Exchange | undefined {
  const value = charge.usdSettlement;
  const quote = value?.quote;
  if (!value || !fields(value, 3) || !quote || !fields(quote, 4) || !billingIdentifier(quote.quoteId)
    || !applicable(quote, charge.cycleStartMs, charge.meteredAtMs)
    || ![charge.grossNano, charge.totalNano, value.grossNano, value.totalNano].every(validNano)
    || convert(charge.grossNano, quote).amount !== BigInt(value.grossNano)
    || convert(charge.totalNano, quote).amount !== BigInt(value.totalNano)) return;
  return { usdNumerator: quote.usdNumerator, sourceDenominator: quote.sourceDenominator };
}

// Core accepts a new revision only under the same currency and quote.
// The earlier gross USD value isn't returned, but must fit the ledger.
export function verifiesPrior(prior: Pick<Basis, "grossNano" | "totalNano" | "budgetNano">, quote: Exchange) {
  return convert(prior.grossNano, quote).amount < (1n << 128n)
    && convert(prior.totalNano, quote).amount === BigInt(prior.budgetNano);
}
