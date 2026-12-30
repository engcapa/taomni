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
  missingStop?: boolean;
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
  const allowSteps = options.get("series") === "1";
  const agentId = taskId === "T-141" ? "Claude Code" : "Codex";
  const runId = "run-billing-1";
  const sequence = allowSteps && data.target?.view === "debugSteps" && data.target.stopLines ? {
    view: "debugSteps", stepCount: data.target.stepCount, stopLines: data.target.stopLines.slice(),
  } : undefined;
  if (command.type === "status") {
    const missing = data.missingStop || options.has("partialSeries");
    const current = active && data.subscriber === subscriptionId && row && data.target
      && (sequence || !data.target.view) ? {
      state: row.state, operationId: row.operationId, expiresAtMs: row.expiresAtMs, targetDigest: data.target.targetDigest,
      ...sequence,
      ...(row.state === "ready" ? { sample: sequence ? {
        operationId: row.operationId, action: "dap.start", view: "debugSteps", stepCount: sequence.stepCount,
        variable: "total", stops: sequence.stopLines.map((line, i) => ({
          line: i === 1 && missing ? 4 : line, value: [21, 42, -3, 21, 1][i],
        })),
      } : {
        operationId: row.operationId, action: "dap.start", line: 4, nextLine: 5,
        variable: "total", before: 21, after: 42,
      } } : {}),
    } : null;
    if (current && row?.state === "ready") data.missingStop = false;
    return { ...base, status: "history", items: row ? [{ ...row }] : [], current };
  }
  const n = typeof command.stepCount === "number" ? command.stepCount : 0;
  const multiple = allowSteps && command.type === "inspectSteps" && [2, 3, 4].includes(n);
  if ((multiple || command.type === "inspect") && !active && command.relativePath === "sum.public.c"
    && command.line === 4 && command.variable === "total") {
    data.review = crypto.randomUUID();
    data.subscriber = subscriptionId;
    data.until = now + 60_000;
    data.target = {
      source: {
        relativePath: "sum.public.c", head: "b".repeat(40), base: "a".repeat(40), bytes: multiple ? 142 : 95,
        sha256: multiple ? "23d1f08e6b4cae91dc57aca2fca32464ffb4d4eb2e3ebc5d582978087a03eeb2" : "c".repeat(64),
      },
      line: 4, nextLine: 5, variable: "total", localCount: 2, timeoutMs: 30_000, debugger: "gdb-15", language: "c17",
      operations: ["dap.start", "dap.breakpoints", "dap.variables", "dap.evaluate", "dap.step"],
      targetDigest: (multiple ? String(n) : "d").repeat(64),
      ...(multiple ? { view: "debugSteps" as const, stepCount: n, stopLines: [4, 5, 6, 7, 8].slice(0, n + 1) } : {}),
    };
    return { ...base, status: "review", review: data.review, expiresAtMs: data.until,
      agentId, runId,
      target: options.has("invalidStep") ? { ...data.target, nextLine: 9 } : structuredClone(data.target) };
  }
  if (data.subscriber !== subscriptionId) throw new Error();
  if (command.type === "stop" && row && active && command.operationId === row.operationId) {
    const status = row.state === "ready" ? "revoked" : "cancelling";
    row.state = row.state === "ready" ? "revoked" : "cancelled";
    row.updatedAtMs = now;
    return { ...base, status, operationId: row.operationId };
  }
  const isBatch = command.type === "startSteps";
  const approval = isBatch ? command.approval as Record<string, unknown> : command;
  if (!data.review || data.review !== approval?.review || !data.until || data.until <= now || !data.target) throw new Error();
  const review = data.review;
  data.review = undefined;
  if (command.type === "withdraw") return { ...base, status: "withdrawn", review };
  if (isBatch !== !!sequence || (!isBatch && command.type !== "start") || active
    || !disclosures.every((k) => approval[k] === true)
    || approval.sha256 !== data.target.source.sha256 || approval.targetDigest !== data.target.targetDigest
    || approval.variable !== "total" || approval.line !== 4) throw new Error();
  if (sequence) {
    const batch = command.batch as Record<string, unknown>;
    if (!batch || batch.stepCount !== sequence.stepCount || batch.agentId !== agentId || batch.runId !== runId
      || batch.dispatchId !== dispatchId || batch.releaseAllSteps !== true
      || JSON.stringify(batch.stopLines) !== JSON.stringify(sequence.stopLines)) throw new Error();
  }
  data.record = {
    operationId: crypto.randomUUID(), state: options.has("holdStep") ? "reading" : "ready",
    startedAtMs: now, updatedAtMs: now, expiresAtMs: now + 90_000, dispatchId,
  };
  data.missingStop = !!sequence && options.has("missingOnce");
  if (options.has("lostStep")) throw new Error();
  return { ...base, ...sequence, status: "started", review, operationId: data.record.operationId,
    expiresAtMs: data.record.expiresAtMs, targetDigest: data.target.targetDigest };
}
