import { invoke } from "@tauri-apps/api/core";
import pins from "../../../src-tauri/src/orchestration/model_artifacts/catalog.json";
import { validModelRoute, type ModelRoute } from "./modelReview";

const command = "orchestration_model_artifacts";
const phases = ["missing", "paused", "unverified", "connecting", "downloading", "verifying",
  "stopping", "failed", "cancelled", "ready"] as const;
const problems = ["digest", "network", "proxy", "http", "source", "range", "file", "write", "space"] as const;

export type ModelPin = (typeof pins)[number];
export type FileOperation = "download" | "verify" | "remove";
export type ModelFile = {
  model: ModelPin;
  receivedBytes: number;
  storage: "none" | "partial" | "final";
  jobId: string | null;
  phase: (typeof phases)[number];
  problem: (typeof problems)[number] | null;
  restarted: boolean;
};
export type ModelInventory = { generation: string; items: ModelFile[]; route: ModelRoute };
export type FileDecision = Pick<ModelFile, "model" | "storage" | "receivedBytes"> & {
  generation: string;
  operation: FileOperation;
  expiresAtMs: number;
  route: ModelRoute | null;
  reviewId: string;
};

const uuid = /^[\da-f]{8}(?:-[\da-f]{4}){3}-[\da-f]{12}$/;
const exact = (value: unknown, keys: string) => !!value && typeof value === "object" && !Array.isArray(value)
  && Object.keys(value).sort().join(" ") === keys;

export function sameModel(model: ModelPin, expected: ModelPin) {
  return exact(model, "bytes filename id repo revision sha256")
    && model.id === expected.id && model.repo === expected.repo && model.revision === expected.revision
    && model.filename === expected.filename && model.bytes === expected.bytes && model.sha256 === expected.sha256;
}

function routeMatches(route: ModelRoute, expected?: ModelRoute) {
  return validModelRoute(route) && exact(route, route.mode === "custom" ? "mode url" : "mode")
    && (!expected || (route.mode === expected.mode
      && (expected.mode !== "custom" || (route.mode === "custom" && route.url === expected.url))));
}

export function transferring(row: ModelFile) {
  return ["connecting", "downloading", "verifying", "stopping"].includes(row.phase);
}

function validFile(row: ModelFile, index: number): boolean {
  if (!exact(row, "jobId model phase problem receivedBytes restarted storage")
    || !sameModel(row.model, pins[index]) || !phases.includes(row.phase)
    || typeof row.restarted !== "boolean" || !["none", "partial", "final"].includes(row.storage)
    || !Number.isSafeInteger(row.receivedBytes) || row.receivedBytes < 0
    || (row.phase === "failed" ? !row.problem || !problems.includes(row.problem) : row.problem !== null)) return false;
  if (row.jobId === null) {
    return !row.restarted && (row.phase === "missing" ? row.storage === "none" && !row.receivedBytes
      : row.phase === "unverified" ? row.storage === "final" : row.phase === "paused" && row.storage === "partial");
  }
  if (typeof row.jobId !== "string" || !uuid.test(row.jobId)) return false;
  if (transferring(row)) return row.receivedBytes <= row.model.bytes;
  if (row.phase === "ready") return row.storage === "final" && row.receivedBytes === row.model.bytes;
  return ["cancelled", "failed"].includes(row.phase) && (row.storage !== "none" || !row.receivedBytes);
}

export function validInventory(value: ModelInventory, generation: string) {
  if (!exact(value, "generation items route") || value.generation !== generation || !routeMatches(value.route)
    || !Array.isArray(value.items) || value.items.length !== pins.length || !value.items.every(validFile)) return false;
  const ids = value.items.map((row) => row.jobId).filter(Boolean);
  return new Set(ids).size === ids.length;
}

async function inventory(generation: string, action: object) {
  const reply = await invoke<ModelInventory>(command, { request: { generation, action } });
  if (!validInventory(reply, generation)) throw new Error();
  return reply;
}

export function listModelFiles(generation: string) {
  return inventory(generation, { type: "list" });
}

export async function prepareFile(generation: string, row: ModelFile, operation: FileOperation, route: ModelRoute) {
  if (transferring(row) || (operation === "download" && (!routeMatches(route) || row.storage === "final"
    || row.receivedBytes > row.model.bytes)) || (operation === "remove" && row.storage === "none")
    || (operation === "verify" && (row.storage !== "final" || row.model.bytes !== row.receivedBytes))) throw new Error();
  const action = { type: "prepare", modelId: row.model.id, operation, ...(operation === "download" ? { route } : {}) };
  const plan = await invoke<FileDecision>(command, { request: { generation, action } });
  if (!exact(plan, "expiresAtMs generation model operation receivedBytes reviewId route storage")
    || plan.generation !== generation || !sameModel(plan.model, row.model)
    || plan.operation !== operation || plan.receivedBytes !== row.receivedBytes || plan.storage !== row.storage
    || typeof plan.reviewId !== "string" || !uuid.test(plan.reviewId) || !Number.isSafeInteger(plan.expiresAtMs)
    || plan.expiresAtMs <= Date.now() || plan.expiresAtMs > Date.now() + 60_000
    || (operation === "download" ? !plan.route || !routeMatches(plan.route, route) : plan.route !== null)) throw new Error();
  return plan;
}

export async function decideFile(plan: FileDecision, confirmed: boolean) {
  if (confirmed && Date.now() >= plan.expiresAtMs) throw new Error();
  const result = await inventory(plan.generation, {
    type: "decide", modelId: plan.model.id, operation: plan.operation, reviewId: plan.reviewId, confirmed,
  });
  const row = result.items.find((item) => item.model.id === plan.model.id);
  if (!row || (confirmed && (plan.operation === "remove" ? row.phase !== "missing"
    : row.jobId !== plan.reviewId || (!!plan.route && !routeMatches(result.route, plan.route))))) throw new Error();
  return result;
}

export async function cancelFile(generation: string, row: ModelFile) {
  if (!transferring(row) || !row.jobId || row.phase === "stopping") throw new Error();
  const reply = await inventory(generation, { type: "cancel", modelId: row.model.id, jobId: row.jobId });
  const current = reply.items.find((item) => item.model.id === row.model.id);
  if (!current || current.jobId !== row.jobId || !["stopping", "cancelled"].includes(current.phase)) throw new Error();
  return reply;
}
