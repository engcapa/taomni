import type { WslReview } from "../../lib/orchestration/wslInventory";

const pending = new WeakMap<object, WslReview>();
const held = new WeakMap<object, () => void>();
const exercised = new WeakSet<object>();

export function wslFixture(owner: { generation: string }, params: Record<string, unknown>, requestId: string) {
  const command = params.command as { type: string; confirmed?: boolean; review?: string };
  const failure = { ok: false, requestId, error: { code: "TOOL_UNAVAILABLE", messageKey: "orch.error.wslListUnavailable" } };
  if (new URLSearchParams(location.search).get("fleetFixture") !== "wsl-list"
    || params.generation !== owner.generation || !command) return failure;
  const bound = { generation: owner.generation, action: "wsl.list" as const };
  if (command.type === "review") {
    held.get(owner)?.();
    const result = { ...bound, review: crypto.randomUUID(), limit: 64, expiresAtMs: Date.now() + 30000 };
    pending.set(owner, result);
    return { ok: true, result, requestId };
  }
  const review = pending.get(owner);
  if (!review || review.review !== command.review) return failure;
  if (command.type === "cancel") {
    pending.delete(owner);
    held.get(owner)?.();
    return { ok: true, requestId, result: { ...bound, review: review.review, cancelled: true } };
  }
  if (command.type !== "list" || !command.confirmed || review.expiresAtMs <= Date.now()) return failure;
  if (!exercised.has(owner) && new URLSearchParams(location.search).get("wslWait") === "1") {
    exercised.add(owner);
    return new Promise((resolve) => {
      held.set(owner, () => { held.delete(owner); resolve(failure); });
    });
  }
  pending.delete(owner);
  return { ok: true, requestId, result: { ...bound, review: review.review, expiresAtMs: review.expiresAtMs,
    distributions: ["Debian-QA", "Ubuntu-QA"] } };
}
