// Isolated renderer states. No URL is fetched and no file is written.
import pins from "../../../src-tauri/src/orchestration/model_artifacts/catalog.json";
import type { FileDecision, FileOperation, ModelFile, ModelInventory } from "../../lib/orchestration/modelArtifacts";
import type { ModelRoute } from "../../lib/orchestration/modelReview";

type Action = {
  type: "list" | "prepare" | "decide" | "cancel";
  modelId: string;
  operation: FileOperation;
  reviewId: string;
  jobId: string;
  confirmed: boolean;
  route: ModelRoute;
};
let view: ModelInventory | undefined;
let plan: FileDecision | undefined;
let resumed = false;
let ticks = 0;

export function resetModelFiles() {
  view = undefined;
  plan = undefined;
  ticks = 0;
  resumed = false;
}

function items(): ModelFile[] {
  return pins.map((model, index) => ({
    model, storage: index === 0 ? "partial" : index === 1 ? "final" : "none",
    phase: index === 0 ? "paused" : index === 1 ? "unverified" : "missing",
    receivedBytes: index === 0 ? 63944668 : index === 1 ? model.bytes : 0,
    restarted: false, problem: null, jobId: null,
  }));
}

export function modelFilesFixture(args: Record<string, unknown>, generation: string) {
  const request = args.request as { generation: string; action: Action };
  if (new URLSearchParams(location.search).get("fleetFixture") !== "model-files"
    || request.generation !== generation) throw new Error();
  if (view?.generation !== generation) {
    resetModelFiles();
    view = { items: items(), generation, route: { mode: "settings" } };
  }
  const action = request.action;
  if (action.type === "list") {
    const active = view.items[0];
    if (active.phase === "stopping") active.phase = "cancelled";
    if (active.restarted && active.phase === "downloading" && ++ticks >= 2) {
      active.phase = "verifying";
      active.receivedBytes = active.model.bytes;
    } else if (active.phase === "verifying") {
      active.phase = "ready";
      active.storage = "final";
    }
    return structuredClone(view);
  }
  const row = view.items.find((entry) => entry.model.id === action.modelId);
  if (!row) throw new Error();
  if (action.type === "prepare") {
    plan = { generation, reviewId: crypto.randomUUID(), model: row.model, expiresAtMs: Date.now() + 58_000,
      storage: row.storage, receivedBytes: row.receivedBytes, operation: action.operation, route: action.route ?? null };
    return structuredClone(plan);
  }
  if (action.type === "cancel" && row.jobId && row.jobId === action.jobId) {
    row.phase = "stopping";
    resumed = true;
    return structuredClone(view);
  }
  if (action.type !== "decide" || plan?.reviewId !== action.reviewId || plan.model.id !== row.model.id
    || action.operation !== plan.operation) throw new Error();
  const approved = plan;
  plan = undefined;
  if (!action.confirmed) return structuredClone(view);
  row.problem = null;
  row.jobId = approved.reviewId;
  row.restarted = false;
  if (approved.operation === "remove") {
    row.phase = "missing";
    row.storage = "none";
    row.jobId = null;
    row.receivedBytes = 0;
  } else if (approved.operation === "verify") {
    row.phase = "ready";
  } else if (approved.route) {
    view.route = approved.route;
    if (row.model.id === pins[2].id) {
      row.problem = "range";
      row.phase = "failed";
    } else {
      row.phase = "downloading";
      row.storage = "partial";
      row.receivedBytes = resumed ? 10000 : 127889338;
      row.restarted = resumed;
    }
  }
  return structuredClone(view);
}
