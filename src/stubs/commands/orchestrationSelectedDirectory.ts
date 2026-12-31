// Browser renderer fixtures only. No filesystem, broker, CLI or user names.
import {
  awaitingCollection, validChoice, type DirectoryChoice, type DirectoryRecord, type DirectoryReview,
} from "../../lib/orchestration/selectedDirectory";

interface Step {
  type: string;
  inspectNames?: boolean;
  folder?: DirectoryChoice;
  names?: string[];
  review?: string;
  digest?: string;
  publicNames?: boolean;
  shareOnce?: boolean;
  operationId?: string;
}
interface Ticket {
  generation: string;
  taskId: string;
  dispatchId: string;
  command: {
    type: string;
    selection: { revision: string; runId: string; subscriptionId: string; step: Step };
  };
}
interface Demo {
  rows: DirectoryRecord[];
  preview?: DirectoryReview;
  owner: string;
}
const samples = new WeakMap<object, Demo>();

function inventory({ relative, kind, maximum }: DirectoryChoice) {
  if (![".", "manual", "empty"].includes(relative)) throw new Error();
  const rows = relative === "empty" ? []
    : relative === "manual" ? kind === "directory" ? ["examples"] : ["Alpha.c", "z.txt"]
    : kind === "directory" ? ["empty", "manual"] : ["README.md"];
  if (rows.length > maximum) throw new Error();
  return rows;
}

export async function selectedDirectoryFixture(args: Record<string, unknown>, state: { generation: string }) {
  const q = new URLSearchParams(window.location.search);
  const { generation, taskId, dispatchId, command } = args.request as Ticket;
  const { revision, runId, subscriptionId, step } = command.selection;
  if (q.get("fleetFixture") !== "selected-directory" || generation !== state.generation || command.type !== "selectedList"
    || taskId !== "T-141" || runId !== "run-billing-1" || dispatchId !== "disp-141" || revision !== "1" || !subscriptionId) {
    throw new Error();
  }
  const demo: Demo = samples.get(state) ?? { rows: [], owner: subscriptionId };
  samples.set(state, demo);
  const now = Date.now();
  const base = { generation, taskId, dispatchId, revision, runId, subscriptionId };
  for (const row of demo.rows) {
    if (awaitingCollection(row) && (now >= row.expiresAtMs || demo.owner !== subscriptionId)) {
      row.state = demo.owner !== subscriptionId ? "revoked" : "expired";
      row.updatedAtMs = now;
    }
  }
  if (demo.owner !== subscriptionId) {
    delete demo.preview;
    demo.owner = subscriptionId;
  }
  if (step.type === "history") return { ...base, status: "history", items: structuredClone(demo.rows) };
  if (step.type === "cancel") {
    const row = demo.rows.find((r) => r.operationId === step.operationId && r.state === "ready");
    if (!row) throw new Error();
    row.state = "revoked";
    row.updatedAtMs = now;
    if (q.has("listCancelLost")) throw new Error();
    return { ...base, status: "revoked", operationId: row.operationId };
  }
  if (demo.rows.some(awaitingCollection)) throw new Error();
  if (step.type === "inspect" && step.folder && validChoice(step.folder) && step.inspectNames) {
    const view: DirectoryReview = {
      agentId: "Claude Code", folder: { ...step.folder }, names: inventory(step.folder),
      digest: "d".repeat(64), review: crypto.randomUUID(), expiresAtMs: now + (q.has("listBrief") ? 3000 : 60000),
    };
    demo.preview = view;
    if (q.has("listDelay")) await new Promise<void>((resolve) => window.setTimeout(resolve, 5000));
    const answer = { ...base, status: "review", ...structuredClone(view) };
    if (q.has("listSplit")) return { ...answer, names: ["pass.md", "word.md"] };
    return q.has("listCorrupt") ? { ...answer, names: ["../bad"] } : answer;
  }
  const old = demo.preview;
  if (!old || old.review !== step.review || old.expiresAtMs <= now) throw new Error();
  delete demo.preview;
  if (step.type === "dismiss") return { ...base, status: "dismissed", review: old.review };
  if (step.type !== "start" || !step.shareOnce || !step.publicNames || old.digest !== step.digest
    || JSON.stringify(old.folder) !== JSON.stringify(step.folder) || JSON.stringify(old.names) !== JSON.stringify(step.names)
    || q.has("listChanged")) throw new Error();
  const operationId = crypto.randomUUID();
  demo.rows.unshift({
    operationId, dispatchId, startedAtMs: now, updatedAtMs: now, expiresAtMs: old.expiresAtMs,
    state: q.has("listConsumed") ? "consumed" : "ready",
  });
  demo.rows = demo.rows.slice(0, 20);
  if (q.has("listLost")) throw new Error();
  return { ...base, status: "started", operationId, digest: old.digest, review: old.review, expiresAtMs: old.expiresAtMs };
}
