import type { ModelTarget, ModelTicket } from "./modelReview";
import { safeModelText } from "./plainModelText";

export const deepSeekAgent = "DeepSeek API";
export const deepSeekProvider = "deepseek";
export const deepSeekCapability = "model.deepseekChat";

export interface DeepSeekResult {
  status: "deepSeekResult";
  generation: string;
  dispatchId: string;
  operationId: string;
  taskId: string;
  revision: string;
  provider: typeof deepSeekProvider;
  model: string;
  accountAlias: string;
  text: string;
  review: string;
  expiresAtMs: number;
  dialog?: never;
}

function modelName(value: unknown) {
  return value === "deepseek-flash" || value === "deepseek-v4-pro";
}

export function safeDeepSeekText(value: unknown, maxBytes: number): value is string {
  return safeModelText(value, maxBytes) && !/(?:^|[^a-z0-9])sk-/i.test(value) && !/[\ud800-\udfff]/u.test(value);
}

export function deepSeekTicket(value: ModelTicket) {
  return value.provider === deepSeekProvider && modelName(value.model)
    && value.endpoint === "https://api.deepseek.com/chat/completions"
    && typeof value.responseStream === "boolean"
    && (value.responseStream ? Number.isSafeInteger(value.verifiedBytes) : value.verifiedBytes === 0)
    && typeof value.availabilityCheck === "boolean"
    && value.ceiling?.requests === 1 && Object.keys(value.ceiling).length === 3
    && (!("previewOnly" in value) || (value.previewOnly === true && "status" in value && value.status === "pending"))
    && !("contextReview" in value || "exercise" in value);
}

function exact(value: unknown, keys: string[]): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value)
    && Object.keys(value).length === keys.length && keys.every((k) => Object.hasOwn(value, k));
}

export function deepSeekBody(raw: string, parsed: unknown, model: string, stream: boolean): boolean {
  const fields = ["model", "messages", "max_tokens", "thinking", "stream"];
  if (stream) fields.push("stream_options");
  if (!exact(parsed, fields)
    || JSON.stringify(parsed) !== raw || parsed.model !== model || !modelName(model) || parsed.stream !== stream
    || (stream && (!exact(parsed.stream_options, ["include_usage"]) || parsed.stream_options.include_usage !== true))
    || !exact(parsed.thinking, ["type"]) || parsed.thinking.type !== "disabled"
    || typeof parsed.max_tokens !== "number" || !Number.isInteger(parsed.max_tokens)
    || parsed.max_tokens < 1 || parsed.max_tokens > 8192
    || !Array.isArray(parsed.messages) || parsed.messages.length !== 1) return false;
  const message: unknown = parsed.messages[0];
  return exact(message, ["role", "content"]) && message.role === "user" && safeDeepSeekText(message.content, 16384);
}

export function validDeepSeekResult(value: DeepSeekResult, target: ModelTarget) {
  return target.agentId === deepSeekAgent && value.provider === deepSeekProvider
    && exact(value, ["status", "generation", "dispatchId", "operationId", "taskId", "revision", "provider",
      "model", "accountAlias", "text", "review", "expiresAtMs"])
    && value.taskId === target.taskId && modelName(value.model)
    && typeof value.revision === "string" && /^[1-9]\d{0,18}$/.test(value.revision)
    && BigInt(value.revision) < (1n << 63n)
    && typeof value.accountAlias === "string" && /^[0-9a-f]{16}$/.test(value.accountAlias)
    && typeof value.review === "string" && /^[0-9a-f]{64}$/.test(value.review)
    && Number.isSafeInteger(value.expiresAtMs) && value.expiresAtMs > 0 && value.expiresAtMs <= Date.now() + 300_000
    && safeDeepSeekText(value.text, 32768);
}
