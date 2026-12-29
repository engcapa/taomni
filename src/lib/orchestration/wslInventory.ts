import { orchestrationRequest } from "./ipc";
import { fields, time, uuid } from "./workerOperation";

const action = "wsl.list";
interface Bound {
  action: typeof action;
  generation: string;
  review: string;
}
export interface WslReview extends Bound {
  expiresAtMs: number;
  limit: number;
}
interface WslResult extends Bound {
  expiresAtMs: number;
  distributions: string[];
}

type Command =
  | { type: "review" }
  | { type: "cancel"; review: string }
  | { type: "list"; review: string; confirmed: true };

function invalid() {
  return new Error("orch.error.wslListUnavailable");
}

async function request<T extends Bound>(generation: string, command: Command, count: number) {
  const requestId = crypto.randomUUID();
  const response = await orchestrationRequest<T>("domain.execute", { generation, action, command }, requestId);
  const result = response.result;
  if (!response.ok || response.error || response.requestId !== requestId || response.next || !result
    || !fields(result, count) || result.generation !== generation || result.action !== action
    || !uuid(result.review) || ("review" in command && result.review !== command.review)) throw invalid();
  return result;
}

function live(ms: number) {
  return time(ms) && ms > Date.now() && ms <= Date.now() + 30000;
}

export async function wslPreview(generation: string) {
  const review = await request<WslReview>(generation, { type: "review" }, 5);
  if (review.limit !== 64 || !live(review.expiresAtMs)) throw invalid();
  return review;
}

export async function cancelWsl({ review, generation }: WslReview) {
  const response = await request<Bound & { cancelled: boolean }>(generation, { type: "cancel", review }, 4);
  if (response.cancelled !== true) throw invalid();
}

export function validDistributions(names: unknown): names is string[] {
  if (!Array.isArray(names) || names.length > 64) return false;
  const seen = new Set<string>();
  for (const name of names) {
    if (typeof name !== "string" || !name || name.length > 128 || name.trim() !== name
      || !/^[\p{L}\p{N}][\p{L}\p{N}_. -]*$/u.test(name) || name.endsWith(".") || name.includes("..")
      || /(?:gh[pousr]_|github_pat_|sk-|AKIA|ASIA)[a-z0-9_-]{8,}/i.test(name)
      || seen.has(name.toLowerCase())) return false;
    seen.add(name.toLowerCase());
  }
  return true;
}

export async function listWsl(plan: WslReview) {
  if (!live(plan.expiresAtMs) || plan.limit !== 64 || !uuid(plan.review) || plan.action !== action) throw invalid();
  const reply = await request<WslResult>(plan.generation, { type: "list", review: plan.review, confirmed: true }, 5);
  if (reply.expiresAtMs !== plan.expiresAtMs || !live(reply.expiresAtMs)
    || !validDistributions(reply.distributions)) throw invalid();
  return reply.distributions;
}
