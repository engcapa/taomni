// The caller can choose a supported owner-only source but cannot mix its
// command, disclosed field, error domain or limit with those of another.
import { orchestrationRequest } from "./ipc";
import { fields, time, uuid } from "./workerOperation";

const modes = {
  "serial.list": { type: "list", field: "names", error: "serial", limit: 32 },
  "nettools.interface_summary": { type: "summarize", field: "counts", error: "interfaces", limit: 64 },
} as const;

export type OwnerAction = keyof typeof modes;
export interface InventoryOwner {
  generation: string;
  subscriptionId: string;
}
interface Bound<K extends OwnerAction> extends InventoryOwner {
  action: K;
  review: string;
}
export interface InventoryReview<K extends OwnerAction> extends Bound<K> {
  limit: (typeof modes)[K]["limit"];
  checkLimit: 9;
  intervalMs: 3000;
  expiresAtMs: number;
}
type Decision =
  | { type: "review" }
  | { type: "list" | "summarize"; review: string; confirmed: true; compareWhileVisible: true }
  | { type: "check" | "cancel"; review: string };

type Problem = "Unavailable" | "Changed" | "Limit" | "Expired";

function validOwner({ generation, subscriptionId }: InventoryOwner) {
  return typeof generation === "string" && generation.length > 0 && typeof subscriptionId === "string"
    && /^sub-[0-9a-f]{12}4[0-9a-f]{3}[89ab][0-9a-f]{15}$/.test(subscriptionId);
}

export function inventoryApi<K extends OwnerAction, Payload>(
  action: K,
  project: (source: unknown) => Payload,
  failure: (issue: Problem) => Error,
) {
  const mode = modes[action];
  const invalid = () => failure("Unavailable");

  async function read<T extends Bound<K>>(owner: InventoryOwner, command: Decision, size: number) {
    if (!validOwner(owner) || ("review" in command && !uuid(command.review))) throw invalid();
    const requestId = crypto.randomUUID();
    const { generation, subscriptionId } = owner;
    const reply = await orchestrationRequest<T>("domain.execute", { generation, subscriptionId, action, command }, requestId);
    if (!reply || reply.requestId !== requestId || reply.next !== undefined) throw invalid();
    if (reply.ok !== true || reply.error) {
      if (!reply.ok && !reply.result && reply.error?.messageKey === "orch.error." + mode.error + "Changed") {
        throw failure("Changed");
      }
      if (!reply.ok && !reply.result && reply.error?.messageKey === "orch.error." + mode.error + "Limit") {
        throw failure("Limit");
      }
      throw invalid();
    }
    const result = reply.result;
    if (!result || !fields(result, size) || result.action !== action || result.generation !== generation
      || result.subscriptionId !== subscriptionId || !uuid(result.review)
      || ("review" in command && result.review !== command.review)) throw invalid();
    return result;
  }

  function valid(plan: InventoryReview<K>) {
    const now = Date.now();
    if (!fields(plan, 8) || plan.action !== action || !uuid(plan.review) || !validOwner(plan)
      || plan.limit !== mode.limit || plan.intervalMs !== 3000 || plan.checkLimit !== 9
      || !time(plan.expiresAtMs) || plan.expiresAtMs > now + 30000) throw invalid();
    if (plan.expiresAtMs <= now) throw failure("Expired");
  }

  async function review(owner: InventoryOwner) {
    const plan = await read<InventoryReview<K>>(owner, { type: "review" }, 8);
    valid(plan);
    return plan;
  }

  async function disclose(plan: InventoryReview<K>) {
    valid(plan);
    const result = await read<Bound<K> & { expiresAtMs: number; [key: string]: unknown }>(plan, {
      type: mode.type, review: plan.review, confirmed: true, compareWhileVisible: true,
    }, 6);
    valid(plan);
    if (result.expiresAtMs !== plan.expiresAtMs) throw invalid();
    return project(result[mode.field]);
  }

  async function compare(plan: InventoryReview<K>, remaining: number) {
    valid(plan);
    if (!Number.isSafeInteger(remaining) || remaining < 1 || remaining > plan.checkLimit) throw invalid();
    const result = await read<Bound<K> & { current: boolean; expiresAtMs: number; checksLeft: number }>(
      plan, { type: "check", review: plan.review }, 7);
    valid(plan);
    if (result.expiresAtMs !== plan.expiresAtMs || result.current !== true
      || result.checksLeft !== remaining - 1) throw invalid();
    return result.checksLeft;
  }

  // Attempt cancellation even when the local display has expired, but
  // never forward the review to a different owner-only action.
  async function cancel(plan: InventoryReview<K>) {
    if (plan.action !== action) throw invalid();
    const result = await read<Bound<K> & { cancelled: boolean }>(plan, { type: "cancel", review: plan.review }, 5);
    if (result.cancelled !== true) throw invalid();
  }

  return { action, review, disclose, compare, cancel };
}
