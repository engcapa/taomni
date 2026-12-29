// Deterministic browser-only lifecycle. No model bytes or child process.
import pins from "../../../src-tauri/src/orchestration/model_artifacts/catalog.json";
import { questionDigest } from "../../lib/orchestration/localChat";

type Example = { review?: string; started?: number; operation?: string; withdrawn?: boolean };
const examples = new WeakMap<object, Example>();

export async function chatExample(state: { generation: string }, args: Record<string, unknown>) {
  const url = new URLSearchParams(window.location.search);
  const { generation, taskId, dispatchId, command } = args.request as {
    generation: string; taskId: string; dispatchId: string;
    command: { type: string; modelId: string; prompt: string; review: string; operationId: string;
      confirmed: boolean; acknowledgePublicChat: boolean };
  };
  if (url.get("fleetFixture") !== "local-chat" || generation !== state.generation
    || !["T-141", "T-142"].includes(taskId) || dispatchId !== "disp-" + taskId.slice(2)) throw new Error();
  const base = { generation, taskId, dispatchId };
  const sample = examples.get(state) ?? {};
  examples.set(state, sample);
  const models = taskId === "T-141" ? pins.slice(0, 2) : [];
  const now = Date.now();
  if (command.type === "list") return { ...base, status: "models", models };
  if (command.type === "history") {
    const start = sample.started;
    return { ...base, status: "history", items: start && taskId === "T-141" ? [{
      dispatchId, operationId: sample.operation, startedAtMs: start, updatedAtMs: now, expiresAtMs: start + 90_000,
      state: sample.withdrawn ? "revoked" : now > start + 90_000 ? "expired" : "ready",
    }] : [] };
  }
  if (command.type === "askPublic") {
    const model = models.find((m) => m.id === command.modelId);
    if (!model) throw new Error();
    const seed = crypto.randomUUID();
    sample.review = seed;
    return { ...base, status: "review", expiresAtMs: now + 60_000, review: seed,
      target: { model, promptBytes: new TextEncoder().encode(command.prompt).length,
        promptSha256: url.has("staleChat") ? "0".repeat(64) : await questionDigest(command.prompt),
        action: "llm.chat", version: __APP_VERSION__, cliSha256: "f".repeat(64), maxTokens: 128 } };
  }
  if (command.type === "cancel" && sample.operation && command.operationId === sample.operation && !sample.withdrawn) {
    sample.withdrawn = true;
    return { ...base, status: "revoked", operationId: sample.operation };
  }
  if (!sample.review || sample.review !== command.review) throw new Error();
  const review = sample.review;
  sample.review = undefined;
  if (command.type === "dismiss") return { ...base, status: "dismissed", review };
  if (command.type !== "start" || !command.confirmed || !command.acknowledgePublicChat) throw new Error();
  sample.started = now;
  sample.withdrawn = false;
  sample.operation = crypto.randomUUID();
  return { ...base, status: "started", operationId: sample.operation, review, expiresAtMs: now + 90_000 };
}
