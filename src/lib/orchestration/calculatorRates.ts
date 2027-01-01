// The public renderer can only request a review, consume its own confirmation
// once or dismiss that operation. No generic module RPC or user payload.
import { orchestrationRequest } from "./ipc";
import { fields, time, uuid } from "./workerOperation";

export const calculatorBinding = {
  moduleId: "taomni-plugin-calculator",
  pluginSlug: "calculator",
  // Review the native mapping and signed package before changing this pin.
  version: "0.1.2",
  command: "calculator/rates/read",
  operationKind: "read_data",
} as const;

export interface RatesOperation {
  subscriptionId: string;
  operationId: string;
}
export interface RatesReview {
  confirmationId: string;
  expiresAtMs: number;
}
export interface RatesSummary {
  base: "EUR";
  date: string;
  currencyCount: number;
}
type Step = "review" | "confirm" | "cancel";
type Receipt = typeof calculatorBinding & {
  phase: "review" | "checked" | "cancelled";
  operationId: string;
};

export function newRatesOperation(subscriptionId: string): RatesOperation {
  if (!/^sub-[0-9a-f]{32}$/.test(subscriptionId)) throw new Error();
  return { subscriptionId, operationId: crypto.randomUUID() };
}

async function issue(op: RatesOperation, phase: Step, confirmation?: string) {
  if (!uuid(op.operationId) || !/^sub-[0-9a-f]{32}$/.test(op.subscriptionId)
    || (phase === "confirm" ? !uuid(confirmation) : confirmation !== undefined)) throw new Error();
  const requestId = crypto.randomUUID();
  const reply = await orchestrationRequest<Receipt>("domain.execute", {
    action: "plugin.invoke",
    ...calculatorBinding,
    operationId: op.operationId,
    subscriptionId: op.subscriptionId,
    phase,
    ...(phase === "confirm" ? { confirmationId: confirmation, approved: true } : {}),
  }, requestId);
  const value = reply?.result;
  // Reject an error hidden behind a nominal success, stale IPC correlation
  // or any unreviewed version, command, operation, slug or extra output.
  if (!fields(reply, 4) || reply.ok !== true || reply.requestId !== requestId
    || typeof reply.seq !== "string" || !/^(?:0|[1-9][0-9]{0,19})$/.test(reply.seq)
    || !value || value.operationId !== op.operationId || value.moduleId !== calculatorBinding.moduleId
    || value.pluginSlug !== calculatorBinding.pluginSlug || value.version !== calculatorBinding.version
    || value.command !== calculatorBinding.command || value.operationKind !== calculatorBinding.operationKind) {
    throw new Error();
  }
  return value;
}

export async function reviewRates(op: RatesOperation): Promise<RatesReview> {
  const value = await issue(op, "review") as Receipt & RatesReview;
  const now = Date.now();
  if (!fields(value, 9) || value.phase !== "review" || !uuid(value.confirmationId)
    || value.confirmationId === op.operationId || !time(value.expiresAtMs)
    || value.expiresAtMs <= now || value.expiresAtMs > now + 45_000) throw new Error();
  return { confirmationId: value.confirmationId, expiresAtMs: value.expiresAtMs };
}

function verifiedDate(raw: string) {
  if (typeof raw !== "string" || !/^[0-9]{4}-[0-9]{2}-[0-9]{2}$/.test(raw)
    || raw < "2026-11-30" || raw > new Date().toISOString().slice(0, 10)) return false;
  const stamp = Date.parse(raw + "T00:00:00Z");
  return Number.isFinite(stamp) && new Date(stamp).toISOString().slice(0, 10) === raw;
}

export async function readRates(op: RatesOperation, review: RatesReview): Promise<RatesSummary | null> {
  if (!time(review.expiresAtMs) || review.expiresAtMs <= Date.now()
    || review.confirmationId === op.operationId) throw new Error();
  const value = await issue(op, "confirm", review.confirmationId) as Receipt & { snapshot: RatesSummary | null };
  if (!fields(value, 8) || value.phase !== "checked") throw new Error();
  const data = value.snapshot;
  if (data === null) return null;
  if (!data || !fields(data, 3) || data.base !== "EUR" || !verifiedDate(data.date)
    || !Number.isInteger(data.currencyCount) || data.currencyCount < 2 || data.currencyCount > 64) {
    throw new Error();
  }
  return { date: data.date, currencyCount: data.currencyCount, base: "EUR" };
}

export async function cancelRates(op: RatesOperation) {
  const value = await issue(op, "cancel");
  if (!fields(value, 7) || value.phase !== "cancelled") throw new Error();
}
