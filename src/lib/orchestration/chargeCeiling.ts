// Validate exact nano-USD strings. A credit can lower the current invoice
// without removing an earlier violation of the same turn's ceiling.
export type ChargeCeiling = {
  requestNanoUsd: string;
  requests: number;
  totalNanoUsd: string;
};

export type BilledCeiling = { totalNanoUsd: string; breached: boolean };

function positive(amount: unknown): amount is string {
  return typeof amount === "string" && /^[1-9]\d{0,17}$/.test(amount);
}

export function validCeiling(value: ChargeCeiling | undefined | null): boolean {
  return value == null || (Number.isSafeInteger(value.requests) && value.requests > 0 && value.requests <= 16
    && positive(value.requestNanoUsd) && positive(value.totalNanoUsd)
    && BigInt(value.requestNanoUsd) * BigInt(value.requests) === BigInt(value.totalNanoUsd));
}

export function validBilledCeiling(value: BilledCeiling | undefined | null, nanoUsd: string | undefined): boolean {
  return value == null || (typeof value === "object" && !Array.isArray(value) && Object.keys(value).length === 2
    && positive(value.totalNanoUsd) && typeof value.breached === "boolean"
    && typeof nanoUsd === "string" && /^(0|[1-9]\d{0,38})$/.test(nanoUsd)
    && (value.breached || BigInt(nanoUsd) <= BigInt(value.totalNanoUsd)));
}
