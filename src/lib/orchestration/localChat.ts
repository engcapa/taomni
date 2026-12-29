import pins from "../../../src-tauri/src/orchestration/model_artifacts/catalog.json";
import { liveRecord, readDatabaseHistory, type DatabaseRecord } from "./databaseSession";
import { chat } from "./localPlan";
import { sameModel, type ModelPin } from "./modelArtifacts";
import { fields, operationApi, time, uuid, type OperationBinding } from "./workerOperation";

const api = operationApi("orchestration_local_chat");
const utf8 = new TextEncoder();

export const chatStates = {
  reading: "orchestration.offlineRunning",
  ready: "orchestration.offlineReady",
  cancelling: "orchestration.offlineStopping",
  cancelled: "orchestration.offlineStopped",
  consumed: "orchestration.offlineClaimed",
  revoked: "orchestration.offlineRevoked",
  expired: "orchestration.offlineExpired",
  failed: "orchestration.offlineFailed",
  interrupted: "orchestration.offlineInterrupted",
  unconfirmed: "orchestration.offlineUnknown",
} as const;
export type ChatRecord = DatabaseRecord & { state: keyof typeof chatStates };
export type ChatOffer = {
  review: string;
  expiresAtMs: number;
  target: {
    action: typeof chat; model: ModelPin; version: string; promptBytes: number;
    promptSha256: string; cliSha256: string; maxTokens: number;
  };
};

export function publicQuestion(value: string) {
  return !!value.trim() && utf8.encode(value).length <= 768
    && !/[\u0000-\u0008\u000b-\u001f\u007f-\u009f\u200b-\u200d\u202a-\u202e\u2066-\u2069\ufeff\ufffd\ud800-\udfff]/u.test(value)
    && !/(?:<\||\|>|<\/?think|-----BEGIN .+KEY|(?:password|token|authorization|secret|api[_-]?key)\s*[:=]\s*\S|bearer\s+\S+|gh[pousr]_[\w-]{8,})/i.test(value);
}

export async function questionDigest(value: string) {
  const bytes = new Uint8Array(await crypto.subtle.digest("SHA-256", utf8.encode(value)));
  return Array.from(bytes, (n) => n.toString(16).padStart(2, "0")).join("");
}

function pinned(model: ModelPin) {
  return pins.some((pin) => sameModel(model, pin));
}

export async function availableModels(binding: OperationBinding) {
  if (!binding.dispatchId) throw new Error();
  const result = await api.request<{ status: string; models: ModelPin[] }>(binding, { type: "list" }, 2);
  if (result.status !== "models" || !Array.isArray(result.models) || result.models.length > pins.length
    || !result.models.every(pinned) || new Set(result.models.map((m) => m.id)).size !== result.models.length) throw new Error();
  return result.models;
}

export async function chatHistory(binding: OperationBinding) {
  const items = await readDatabaseHistory(binding, api.request);
  if (!items.every((r): r is ChatRecord => Object.hasOwn(chatStates, r.state))) throw new Error();
  return items;
}

export async function reviewPrompt(binding: OperationBinding, model: ModelPin, prompt: string) {
  if (!binding.dispatchId || !pinned(model) || !publicQuestion(prompt)) throw new Error();
  const [reply, hash] = await Promise.all([
    api.request<ChatOffer & { status: string }>(binding, { type: "askPublic", prompt, modelId: model.id }, 4),
    questionDigest(prompt),
  ]);
  const target = reply.target;
  if (reply.status !== "review" || !uuid(reply.review) || !time(reply.expiresAtMs)
    || reply.expiresAtMs <= Date.now() || reply.expiresAtMs > Date.now() + 60_000 || !fields(target, 7)
    || target.action !== chat || !sameModel(target.model, model) || target.version !== __APP_VERSION__
    || target.promptSha256 !== hash || target.promptBytes !== utf8.encode(prompt).length
    || target.maxTokens !== 128 || typeof target.cliSha256 !== "string" || !/^[0-9a-f]{64}$/.test(target.cliSha256)
    || /^0+$/.test(target.cliSha256)) throw new Error();
  return { review: reply.review, expiresAtMs: reply.expiresAtMs, target };
}

export function decideChat(binding: OperationBinding, offer: ChatOffer, share: boolean) {
  if (!binding.dispatchId || (share && offer.expiresAtMs <= Date.now())) throw new Error();
  return api.decide(binding, offer.review, share, false, share ? "chat" : undefined);
}

export const chatOpen = liveRecord;
export const cancelChat = api.cancel;
