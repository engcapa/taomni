// Browser-only synthetic graph. Never opens a path, a service or a CLI.
import type { DependencyGraph, GraphReview } from "../../lib/orchestration/includeGraph";
import { awaitingCollection, type WorktreeRecord } from "../../lib/orchestration/worktreeDisclosure";

interface Step {
  type: string;
  entries?: string[];
  maximum?: number;
  inspectEntries?: boolean;
  inspectHeader?: boolean;
  review?: string;
  digest?: string;
  ordinal?: number;
  relative?: string;
  graph?: DependencyGraph;
  publicGraph?: boolean;
  shareOnce?: boolean;
  operationId?: string;
}
interface Ticket {
  generation: string;
  taskId: string;
  dispatchId: string;
  command: {
    type: string;
    graph: { revision: string; runId: string; subscriptionId: string; step: Step };
  };
}
interface Demo {
  rows: WorktreeRecord[];
  owner: string;
  preview?: GraphReview;
  historyLost?: boolean;
}
const samples = new WeakMap<object, Demo>();
const files = ["main.cpp", "src/check.cpp", "src/adapter.hpp", "src/common/types.hpp"];
const links = [[3, 4], [4], [4], []];

function stage(opened: number, maximum: number, expiresAtMs: number): GraphReview {
  const graph = {
    entries: 2, maximum, links: links.slice(0, opened), impacts: [[1], [1, 2]],
    files: files.slice(0, opened).map((relative, i) => ({ relative, bytes: 64 + i, sha256: String(i + 4).repeat(64) })),
    pending: files.slice(opened),
  };
  return { graph, review: crypto.randomUUID(), digest: String(opened).repeat(64), expiresAtMs, agentId: "Claude Code" };
}

export async function includeGraphFixture(args: Record<string, unknown>, state: { generation: string }) {
  const q = new URLSearchParams(window.location.search);
  const { generation, taskId, dispatchId, command } = args.request as Ticket;
  const { revision, runId, subscriptionId, step } = command.graph;
  if (q.get("fleetFixture") !== "include-graph" || command.type !== "includeGraph" || generation !== state.generation
    || taskId !== "T-141" || dispatchId !== "disp-141" || runId !== "run-billing-1" || revision !== "1" || !subscriptionId) {
    throw new Error();
  }
  const demo: Demo = samples.get(state) ?? { owner: subscriptionId, rows: [] };
  samples.set(state, demo);
  const now = Date.now();
  const base = { generation, taskId, dispatchId, revision, runId, subscriptionId };
  for (const row of demo.rows) {
    if (awaitingCollection(row) && (demo.owner !== subscriptionId || now >= row.expiresAtMs)) {
      row.state = demo.owner !== subscriptionId ? "revoked" : "expired";
      row.updatedAtMs = now;
    }
  }
  if (demo.preview && (demo.owner !== subscriptionId || demo.preview.expiresAtMs <= now)) delete demo.preview;
  demo.owner = subscriptionId;
  if (step.type === "history") {
    if (q.has("graphHistoryLost") && demo.rows.length > 0 && !demo.historyLost) {
      demo.historyLost = true;
      throw new Error();
    }
    return { ...base, status: "history", items: structuredClone(demo.rows) };
  }
  if (step.type === "cancel") {
    const row = demo.rows.find((r) => r.state === "ready" && r.operationId === step.operationId);
    if (!row) throw new Error();
    row.state = "revoked";
    row.updatedAtMs = now;
    if (q.has("graphCancelLost")) throw new Error();
    return { ...base, status: "revoked", operationId: row.operationId };
  }
  if (demo.rows.some(awaitingCollection)) throw new Error();
  if (step.type === "begin") {
    if (demo.preview || !step.inspectEntries || !step.maximum || !Number.isInteger(step.maximum)
      || step.maximum < 2 || step.maximum > 8 || JSON.stringify(step.entries) !== JSON.stringify(files.slice(0, 2))) throw new Error();
    const view = stage(2, step.maximum, now + (q.has("graphBrief") ? 2200 : 60000));
    demo.preview = view;
    return { ...base, status: "review", ...structuredClone(view) };
  }
  const old = demo.preview;
  if (!old || step.review !== old.review) throw new Error();
  delete demo.preview;
  if (step.type === "dismiss") return { ...base, status: "dismissed", review: old.review };
  if (step.digest !== old.digest) throw new Error();
  if (step.type === "read") {
    if (!step.inspectHeader || !old.graph.pending.length || step.relative !== old.graph.pending[0]
      || step.ordinal !== old.graph.files.length + 1 || q.has("graphMissing")) throw new Error();
    const view = stage(step.ordinal, old.graph.maximum, old.expiresAtMs);
    demo.preview = view;
    if (q.has("graphDelay")) await new Promise((done) => window.setTimeout(done, 3500));
    const result = { ...base, status: "review", ...structuredClone(view) };
    return q.has("graphCorrupt") ? { ...result, graph: { ...view.graph, impacts: [[1], [2]] } } : result;
  }
  if (step.type !== "start" || old.graph.pending.length || !step.publicGraph || !step.shareOnce
    || !step.graph || JSON.stringify(step.graph.files) !== JSON.stringify(old.graph.files)
    || JSON.stringify(step.graph.links) !== JSON.stringify(old.graph.links)
    || JSON.stringify(step.graph.impacts) !== JSON.stringify(old.graph.impacts)
    || step.graph.pending.length || step.graph.maximum !== old.graph.maximum || step.graph.entries !== old.graph.entries
    || q.has("graphChanged")) throw new Error();
  const operationId = crypto.randomUUID();
  demo.rows.unshift({
    operationId, dispatchId, startedAtMs: now, updatedAtMs: now, expiresAtMs: old.expiresAtMs,
    state: q.has("graphConsumed") ? "consumed" : "ready",
  });
  demo.rows = demo.rows.slice(0, 20);
  if (q.has("graphLost")) throw new Error();
  return { ...base, status: "started", operationId, digest: old.digest, review: old.review, expiresAtMs: old.expiresAtMs };
}
