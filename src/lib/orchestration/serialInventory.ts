// Only the original main window can review a Linux registration snapshot.
// Do not turn this private capability into a Worker action or a port picker.
import { orchestrationRequest } from "./ipc";
import { fields, time, uuid } from "./workerOperation";

const action = "serial.list";
export interface SerialOwner {
  generation: string;
  subscriptionId: string;
}
interface Bound extends SerialOwner {
  action: typeof action;
  review: string;
}
export interface SerialReview extends Bound {
  limit: 32;
  checkLimit: 9;
  intervalMs: 3000;
  expiresAtMs: number;
}

type Decision =
  | { type: "review" }
  | { type: "list"; review: string; confirmed: true; compareWhileVisible: true }
  | { type: "check"; review: string }
  | { type: "cancel"; review: string };

export type SerialProblem = "serialUnavailable" | "serialChanged" | "serialLimit" | "serialExpired";

export class SerialFailure extends Error {
  readonly problem: SerialProblem;
  constructor(problem: SerialProblem = "serialUnavailable") {
    super(problem);
    this.problem = problem;
  }
}

function validOwner({ generation, subscriptionId }: SerialOwner) {
  return typeof generation === "string" && generation.length > 0 && typeof subscriptionId === "string"
    && /^sub-[0-9a-f]{12}4[0-9a-f]{3}[89ab][0-9a-f]{15}$/.test(subscriptionId);
}

export function validRegistrations(value: unknown): value is string[] {
  if (!Array.isArray(value) || value.length > 32) return false;
  let previous = -1;
  for (const name of value) {
    if (typeof name !== "string" || name.length > 10) return false;
    const match = /^tty(ACM|USB)(0|[1-9][0-9]{0,3})$/.exec(name);
    if (!match || Number(match[2]) > 4095) return false;
    const rank = (match[1] === "USB" ? 4096 : 0) + Number(match[2]);
    if (rank <= previous) return false;
    previous = rank;
  }
  return true;
}

async function read<T extends Bound>(owner: SerialOwner, command: Decision, size: number) {
  if (!validOwner(owner) || ("review" in command && !uuid(command.review))) throw new SerialFailure();
  const requestId = crypto.randomUUID();
  const { generation, subscriptionId } = owner;
  const reply = await orchestrationRequest<T>("domain.execute", { generation, subscriptionId, action, command }, requestId);
  if (!reply || reply.requestId !== requestId || reply.next !== undefined) throw new SerialFailure();
  if (reply.ok !== true || reply.error) {
    if (!reply.ok && !reply.result && reply.error?.messageKey === "orch.error.serialChanged") {
      throw new SerialFailure("serialChanged");
    }
    if (!reply.ok && !reply.result && reply.error?.messageKey === "orch.error.serialLimit") {
      throw new SerialFailure("serialLimit");
    }
    throw new SerialFailure();
  }
  const result = reply.result;
  if (!result || !fields(result, size) || result.action !== action || result.generation !== generation
    || result.subscriptionId !== subscriptionId || !uuid(result.review)
    || ("review" in command && result.review !== command.review)) throw new SerialFailure();
  return result;
}

function valid(plan: SerialReview) {
  const now = Date.now();
  if (!fields(plan, 8) || plan.action !== action || !uuid(plan.review) || !validOwner(plan)
    || plan.limit !== 32 || plan.intervalMs !== 3000 || plan.checkLimit !== 9
    || !time(plan.expiresAtMs) || plan.expiresAtMs > now + 30000) throw new SerialFailure();
  if (plan.expiresAtMs <= now) throw new SerialFailure("serialExpired");
}

export async function reviewSerial(owner: SerialOwner) {
  const plan = await read<SerialReview>(owner, { type: "review" }, 8);
  valid(plan);
  return plan;
}

export async function listSerial(plan: SerialReview) {
  valid(plan);
  const result = await read<Bound & { names: unknown; expiresAtMs: number }>(plan, {
    type: "list", review: plan.review, confirmed: true, compareWhileVisible: true,
  }, 6);
  valid(plan);
  if (result.expiresAtMs !== plan.expiresAtMs || !validRegistrations(result.names)) throw new SerialFailure();
  return [...result.names];
}

export async function compareSerial(plan: SerialReview, remaining: number) {
  valid(plan);
  if (!Number.isSafeInteger(remaining) || remaining < 1 || remaining > plan.checkLimit) throw new SerialFailure();
  const result = await read<Bound & { current: boolean; expiresAtMs: number; checksLeft: number }>(
    plan, { type: "check", review: plan.review }, 7);
  valid(plan);
  if (result.expiresAtMs !== plan.expiresAtMs || result.current !== true
    || result.checksLeft !== remaining - 1) throw new SerialFailure();
  return result.checksLeft;
}

// Cancellation must still be attempted after the local display expires.
export async function cancelSerial(plan: SerialReview) {
  const result = await read<Bound & { cancelled: boolean }>(plan, { type: "cancel", review: plan.review }, 5);
  if (result.cancelled !== true) throw new SerialFailure();
}
