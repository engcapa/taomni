// Renderer-only fixture. Nothing here opens a source file, launches GDB,
// or provides any native process evidence.
import { disclosures, type Preview, type RecordRow } from "../../lib/orchestration/debugStep";
import type { OperationBinding } from "../../lib/orchestration/workerOperation";

type Data = {
  review?: string;
  until?: number;
  subscriber?: string;
  target?: Preview;
  record?: RecordRow;
};
const sessions = new WeakMap<object, Map<string, Data>>();

export function debugExample(lifecycle: object, binding: OperationBinding, raw: unknown) {
  const options = new URLSearchParams(window.location.search);
  if (options.get("fleetFixture") !== "debug-step") throw new Error();
  const { taskId, dispatchId } = binding;
  if (taskId !== "T-141" && taskId !== "T-142" || dispatchId !== "disp-" + taskId.slice(2)) throw new Error();
  const request = raw as { type: string; sample?: { subscriptionId: string; command: Record<string, unknown> } };
  const input = request.sample;
  if (request.type !== "debugSample" || !input?.subscriptionId || !input.command) throw new Error();
  const { subscriptionId, command } = input;
  const key = JSON.stringify([binding.generation, taskId, dispatchId]);
  const entries = sessions.get(lifecycle) ?? new Map<string, Data>();
  sessions.set(lifecycle, entries);
  const data: Data = entries.get(key) ?? {};
  entries.set(key, data);
  const now = Date.now();
  const row = data.record;
  if (row && (row.state === "reading" || row.state === "ready") && row.expiresAtMs <= now) {
    row.state = "expired";
    row.updatedAtMs = now;
  }
  const base = { ...binding, subscriptionId };
  const active = row?.state === "reading" || row?.state === "ready";
  if (command.type === "status") {
    const current = active && data.subscriber === subscriptionId && row && data.target ? {
      state: row.state, operationId: row.operationId, expiresAtMs: row.expiresAtMs, targetDigest: data.target.targetDigest,
      ...(row.state === "ready" ? { sample: {
        operationId: row.operationId, action: "dap.start", line: 4, nextLine: 5,
        variable: "total", before: 21, after: 42,
      } } : {}),
    } : null;
    return { ...base, status: "history", items: row ? [{ ...row }] : [], current };
  }
  if (command.type === "inspect" && !active && command.relativePath === "sum.public.c"
    && command.line === 4 && command.variable === "total") {
    data.review = crypto.randomUUID();
    data.subscriber = subscriptionId;
    data.until = now + 60_000;
    data.target = {
      source: { relativePath: "sum.public.c", sha256: "c".repeat(64), head: "b".repeat(40), base: "a".repeat(40), bytes: 95 },
      line: 4, nextLine: 5, variable: "total", localCount: 2, timeoutMs: 30_000, debugger: "gdb-15", language: "c17",
      operations: ["dap.start", "dap.breakpoints", "dap.variables", "dap.evaluate", "dap.step"],
      targetDigest: "d".repeat(64),
    };
    return { ...base, status: "review", review: data.review, expiresAtMs: data.until,
      agentId: taskId === "T-141" ? "Claude Code" : "Codex", runId: "run-billing-1",
      target: options.has("invalidStep") ? { ...data.target, nextLine: 9 } : structuredClone(data.target) };
  }
  if (data.subscriber !== subscriptionId) throw new Error();
  if (command.type === "stop" && row && active && command.operationId === row.operationId) {
    const status = row.state === "ready" ? "revoked" : "cancelling";
    row.state = row.state === "ready" ? "revoked" : "cancelled";
    row.updatedAtMs = now;
    return { ...base, status, operationId: row.operationId };
  }
  if (!data.review || data.review !== command.review || !data.until || data.until <= now || !data.target) throw new Error();
  const review = data.review;
  data.review = undefined;
  if (command.type === "withdraw") return { ...base, status: "withdrawn", review };
  if (command.type !== "start" || active || !disclosures.every((k) => command[k] === true)
    || command.sha256 !== data.target.source.sha256 || command.targetDigest !== data.target.targetDigest
    || command.variable !== "total" || command.line !== 4) throw new Error();
  data.record = {
    operationId: crypto.randomUUID(), state: options.has("holdStep") ? "reading" : "ready",
    startedAtMs: now, updatedAtMs: now, expiresAtMs: now + 90_000, dispatchId,
  };
  if (options.has("lostStep")) throw new Error();
  return { ...base, status: "started", review, operationId: data.record.operationId,
    expiresAtMs: data.record.expiresAtMs, targetDigest: data.target.targetDigest };
}
